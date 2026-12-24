//! The ceiling on a supervised program ([`crate::supervise::Slot`]): its
//! tree, the program and every descendant `sysinfo` finds by parent, and on
//! Unix by the group the program leads, sampled each [`SAMPLE`]. A
//! descendant whose parent has exited is reparented: in the bubblewrap
//! sandbox to its init, in the tree; outside it, out of the tree, where
//! only the group counts it, so one that has also left the group
//! (`setsid`), and on Windows any, is not counted. Each process counts its
//! physical footprint: on macOS `ri_phys_footprint` (a clean mapped file's
//! pages not at all, an anonymous page shared in each that maps it), on
//! Linux `Pss` (a page shared by n processes a 1/n share in each), on
//! Windows its private bytes. Past [`Ceiling::footprint`] bytes together, or
//! where it has a [`Ceiling::cpu`] past its CPU-seconds within any window,
//! the [`Sampler`] records why and ends the run through the run's own kill,
//! never by pid, so its exit reads the sentence and counts as an exit.
//! A written plugin's process runs under [`Ceiling::WRITTEN`] (decision 17,
//! Fault4), every sidecar under [`Ceiling::SIDECAR`], every registry run and
//! checker under [`Ceiling::TOOL`], every child under [`crate::child::CHILD`],
//! and a plugin's children together, their [`Trees`], under
//! [`crate::child::CHILDREN`].
//! A descendant born and reaped between two samples is never seen: on Linux
//! its CPU counts as it lands in its reaper's `cutime` and `cstime`, past
//! what was counted of it while seen, where its reaper is in the tree (an
//! orphan's is the bubblewrap sandbox's init; outside the sandbox, not).
//! macOS and Windows do not read that counter, so there such a descendant's
//! CPU is not counted; nor, anywhere, is that of a child no one waits for.
//! `taji-script`'s `rustc.rs` watchdog is a compile's tree's memory and
//! wall clock within one wait; this is a tree's memory and CPU over a life.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::process::seconds;

/// How often a run's tree is sampled.
pub(crate) const SAMPLE: Duration = Duration::from_secs(1);

/// What a process tree may hold: `footprint` bytes, and where it has one,
/// its `cpu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ceiling {
    pub footprint: u64,
    pub cpu: Option<CpuWindow>,
}

/// `s` CPU-seconds within any `window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuWindow {
    pub s: u64,
    pub window: Duration,
}

impl Ceiling {
    /// A written plugin's: 2 GiB, and 240 s of CPU in 60 s.
    pub const WRITTEN: Self = Self {
        footprint: 2 << 30,
        cpu: Some(CpuWindow {
            s: 240,
            window: Duration::from_secs(60),
        }),
    };

    /// A sidecar's: 4 GiB, and no CPU window.
    pub const SIDECAR: Self = Self {
        footprint: 4 << 30,
        cpu: None,
    };

    /// A registry run's or a checker's, a toolchain's run as a child's is:
    /// 4 GiB, and no CPU window, which a lay's compile would pass.
    pub const TOOL: Self = Self {
        footprint: 4 << 30,
        cpu: None,
    };
}

/// One process of a tree: its pid and start time, so a recycled pid is another.
type Key = (u32, u64);

/// A process's CPU so far in ms: its own, and its waited-for descendants'
/// (`reaped`), `None` where not read; and whether its bytes are its resident
/// size, its footprint not having been read.
#[derive(Debug, Clone, Copy)]
struct Cpu {
    own: u64,
    reaped: Option<u64>,
    resident: bool,
}

/// One sample of a process: who, its physical footprint in bytes, its CPU.
type Seen = (Key, u64, Cpu);

/// A tree's samples against its ceiling.
struct Tally {
    ceiling: Ceiling,
    /// Each process's own and reaped CPU at the last sample.
    last: HashMap<Key, (u64, u64)>,
    /// What was counted of processes now gone, own and reaped, that no
    /// reaper's `reaped` has yet been seen to take in.
    owed: u64,
    /// The CPU each sample found spent since the one before, in ms, with when.
    spent: VecDeque<(Instant, u64)>,
}

impl Tally {
    fn new(ceiling: Ceiling) -> Self {
        Self {
            ceiling,
            last: HashMap::new(),
            owed: 0,
            spent: VecDeque::new(),
        }
    }

    /// The breach `tree`, sampled `at`, makes, said. A process first seen
    /// counts all its CPU; one gone since counts nothing more itself, and
    /// what its reaper's `reaped` grows by counts past what was counted of it.
    fn take(&mut self, at: Instant, tree: &[Seen]) -> Option<String> {
        let Ceiling { footprint, cpu } = self.ceiling;
        let held = tree.iter().map(|&(_, bytes, _)| bytes).sum::<u64>();
        if held > footprint {
            let resident = tree.iter().filter(|(_, _, cpu)| cpu.resident).count();
            let counted = match resident {
                0 => String::new(),
                n => format!(" (resident size counted for {n} processes)"),
            };
            return Some(format!(
                "ceiling: memory {} past {}{counted}",
                measured(held),
                size(footprint)
            ));
        }
        let CpuWindow { s: cpu_s, window } = cpu?;
        let (mut own, mut reaped) = (0, 0);
        let now: HashMap<Key, (u64, u64)> = (tree.iter())
            .map(|&(key, _, cpu)| {
                let (was, were) = self.last.get(&key).copied().unwrap_or((0, 0));
                // Not read (another OS, or its process gone since the sample): as it was.
                let are = cpu.reaped.unwrap_or(were);
                own += cpu.own.saturating_sub(was);
                reaped += are.saturating_sub(were);
                (key, (cpu.own, are))
            })
            .collect();
        self.owed += (self.last.iter())
            .filter(|(key, _)| !now.contains_key(key))
            .map(|(_, (was, were))| was + were)
            .sum::<u64>();
        let landed = reaped.min(self.owed);
        self.owed -= landed;
        let spent = own + reaped - landed;
        self.last = now;
        self.spent.push_back((at, spent));
        while (self.spent.front()).is_some_and(|&(then, _)| at.duration_since(then) >= window) {
            self.spent.pop_front();
        }
        let within: u64 = self.spent.iter().map(|&(_, ms)| ms).sum();
        (within > cpu_s.saturating_mul(1000))
            .then(|| format!("ceiling: {cpu_s} s of CPU in {}", seconds(window)))
    }
}

/// What was measured, `4.3 GiB`, `256.5 MiB`, or bytes.
fn measured(bytes: u64) -> String {
    let tenth = |unit: u64| (u128::from(bytes) * 10 + u128::from(unit) / 2) / u128::from(unit);
    let fixed = |unit: u64, name: &str| format!("{}.{} {name}", tenth(unit) / 10, tenth(unit) % 10);
    match bytes {
        b if b >= 1 << 30 => fixed(1 << 30, "GiB"),
        b if b >= 1 << 20 => fixed(1 << 20, "MiB"),
        b => format!("{b} bytes"),
    }
}

/// `2 GiB`, `256 MiB`, or bytes.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 && b % (1 << 30) == 0 => format!("{} GiB", b >> 30),
        b if b >= 1 << 20 && b % (1 << 20) == 0 => format!("{} MiB", b >> 20),
        b => format!("{b} bytes"),
    }
}

/// `root`, the processes of the group it leads where it leads one, and
/// their descendants, as `system` last saw them. A child is one whose
/// parent is in the tree and that started no earlier than it, so a process
/// naming a recycled pid as its parent (Windows keeps a dead parent's pid)
/// is not taken in; nor is a process of the group that started before `root`.
fn tree(system: &System, root: Pid) -> Vec<Seen> {
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    let mut next = vec![(root, 0)];
    // A root in another's group, the kernel's say, leads none.
    let led = system.process(root).and_then(|p| {
        let group = group(root)?;
        (u32::try_from(group).ok() == Some(root.as_u32())).then_some((group, p.start_time()))
    });
    for (pid, p) in system.processes() {
        if p.thread_kind().is_some() {
            continue;
        }
        if let Some(parent) = p.parent() {
            children.entry(parent).or_default().push(*pid);
        }
        if let Some((led, started)) = led
            && *pid != root
            && group(*pid) == Some(led)
        {
            next.push((*pid, started));
        }
    }
    let (mut tree, mut taken) = (Vec::new(), HashSet::new());
    while let Some((pid, after)) = next.pop() {
        let Some(p) = system.process(pid) else {
            continue;
        };
        if p.start_time() < after || !taken.insert(pid) {
            continue;
        }
        let read = footprint(pid);
        let cpu = Cpu {
            own: p.accumulated_cpu_time(),
            reaped: reaped(pid),
            resident: read.is_none(),
        };
        // Not read (a Linux before 4.14 has no `smaps_rollup`): its resident size.
        let bytes = read.unwrap_or_else(|| p.memory());
        tree.push(((pid.as_u32(), p.start_time()), bytes, cpu));
        let started = p.start_time();
        next.extend((children.get(&pid).into_iter().flatten()).map(|&c| (c, started)));
    }
    tree
}

/// The process group `pid` is in, `None` where it is not read. A group's
/// id is its leader's pid, and no pid is given out while a group holds it.
#[cfg(unix)]
pub(crate) fn group(pid: Pid) -> Option<i32> {
    let pid = i32::try_from(pid.as_u32()).ok()?;
    // SAFETY: getpgid(2) on a pid reads its group and writes nothing.
    let group = unsafe { libc::getpgid(pid) };
    (group > 0).then_some(group)
}

/// Windows has no process group a descendant stays in: see the module's
/// paragraph.
#[cfg(not(unix))]
pub(crate) fn group(_: Pid) -> Option<i32> {
    None
}

/// The CPU, in ms, of the descendants `pid` has waited for: `cutime` and
/// `cstime`, fields 16 and 17 of `/proc/<pid>/stat`, which `sysinfo` leaves.
#[cfg(target_os = "linux")]
fn reaped(pid: Pid) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Past the command, which may hold spaces and parentheses, the state is field 3.
    let mut fields = stat
        .get(stat.rfind(')')? + 1..)?
        .split_whitespace()
        .skip(13);
    let mut field = || fields.next()?.parse::<u64>().ok();
    let ticks = field()?.checked_add(field()?)?;
    // SAFETY: sysconf(3) with a constant name reads a figure and writes nothing.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    ticks.saturating_mul(1000).checked_div(hz)
}

/// Not read off Linux: see the module's paragraph.
#[cfg(not(target_os = "linux"))]
fn reaped(_: Pid) -> Option<u64> {
    None
}

/// Process `pid`'s physical footprint in bytes, `top`'s `MEM`.
#[cfg(target_os = "macos")]
fn footprint(pid: Pid) -> Option<u64> {
    let pid = i32::try_from(pid.as_u32()).ok()?;
    // SAFETY: a zeroed `rusage_info_v2` is a valid value of a C struct of integers.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a `rusage_info_v2`, which RUSAGE_INFO_V2 fills.
    let got = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
    (got == 0).then_some(info.ri_phys_footprint)
}

/// Process `pid`'s proportional set size in bytes: `Pss` of
/// `/proc/<pid>/smaps_rollup`, which `sysinfo` leaves.
#[cfg(target_os = "linux")]
fn footprint(pid: Pid) -> Option<u64> {
    let rollup = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let kb = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    let kb: u64 = kb.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kb.checked_mul(1024)
}

/// Process `pid`'s private bytes, its `PrivateUsage`.
#[cfg(windows)]
fn footprint(pid: Pid) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: OpenProcess on any pid answers a handle or null.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid.as_u32()) };
    if process.is_null() {
        return None;
    }
    // SAFETY: `process` is open with the query right, `counters` is a
    // `PROCESS_MEMORY_COUNTERS_EX` of `size` bytes on this stack, and the
    // handle is closed once.
    let got = unsafe {
        let got = GetProcessMemoryInfo(process, (&raw mut counters).cast(), size);
        CloseHandle(process);
        got
    };
    if got == 0 {
        return None;
    }
    u64::try_from(counters.PrivateUsage).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn footprint(_: Pid) -> Option<u64> {
    None
}

/// A run's sampler, on a thread of its own until it is dropped, its tree is
/// gone, or it breaches.
pub(crate) struct Sampler {
    _stop: mpsc::Sender<()>,
    breach: Arc<OnceLock<String>>,
}

impl Sampler {
    /// Samples the tree of process `pid` against `ceiling`; at a breach,
    /// records it and sends `kill`.
    pub(crate) fn start(pid: u32, ceiling: Ceiling, kill: mpsc::Sender<()>) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let breach = Arc::new(OnceLock::new());
        let said = breach.clone();
        std::thread::spawn(move || {
            let Ok(mut system) = System::new() else {
                return;
            };
            let (root, mut tally) = (Pid::from_u32(pid), Tally::new(ceiling));
            loop {
                refresh(&mut system);
                let tree = tree(&system, root);
                if tree.is_empty() {
                    return;
                }
                if let Some(why) = tally.take(Instant::now(), &tree) {
                    let _ = said.set(why);
                    let _ = kill.send(());
                    return;
                }
                if !matches!(stopped.recv_timeout(SAMPLE), Err(RecvTimeoutError::Timeout)) {
                    return;
                }
            }
        });
        Self {
            _stop: stop,
            breach,
        }
    }

    /// The breach that ended its run, said.
    pub(crate) fn breach(&self) -> Option<String> {
        self.breach.get().cloned()
    }
}

/// Every process's memory and CPU read again.
fn refresh(system: &mut System) {
    let what = ProcessRefreshKind::nothing()
        .without_tasks()
        .with_memory()
        .with_cpu();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
}

/// Several programs' trees, sampled together: a plugin's children's total.
pub(crate) struct Trees(Option<System>);

impl Trees {
    pub(crate) fn new() -> Self {
        Self(System::new().ok())
    }

    /// The physical footprint of the trees of `roots` together, in bytes, a
    /// process in two of them counted once.
    pub(crate) fn footprint(&mut self, roots: impl IntoIterator<Item = u32>) -> u64 {
        let Some(system) = self.0.as_mut() else {
            return 0;
        };
        refresh(system);
        let mut seen = HashSet::new();
        (roots.into_iter())
            .flat_map(|root| tree(system, Pid::from_u32(root)))
            .filter(|&(key, _, _)| seen.insert(key))
            .map(|(_, bytes, _)| bytes)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    const SMALL: Ceiling = Ceiling {
        footprint: 100 << 20,
        cpu: Some(CpuWindow {
            s: 2,
            window: Duration::from_secs(10),
        }),
    };

    fn at(start: Instant, s: u64) -> Instant {
        start + Duration::from_secs(s)
    }

    /// `ms` of its own, its reaped not read.
    fn own(ms: u64) -> Cpu {
        Cpu {
            own: ms,
            reaped: None,
            resident: false,
        }
    }

    /// `own` ms of its own, and `reaped` of the descendants it waited for.
    fn and(own: u64, reaped: u64) -> Cpu {
        Cpu {
            own,
            reaped: Some(reaped),
            resident: false,
        }
    }

    /// Samples in turn: the second each was taken, what it saw and what is said of it.
    type Walk<'a> = &'a [(u64, &'a [Seen], Option<&'a str>)];

    /// `steps` taken by one tally of `ceiling`.
    fn walk(case: &str, ceiling: Ceiling, steps: Walk<'_>) {
        let (mut tally, start) = (Tally::new(ceiling), Instant::now());
        for (i, &(s, tree, said)) in steps.iter().enumerate() {
            assert_eq!(
                tally.take(at(start, s), tree).as_deref(),
                said,
                "{case}: sample {i}, at {s} s"
            );
        }
    }

    /// Memory past the ceiling's, or CPU where the ceiling bounds it: a sidecar's CPU never is.
    #[test]
    fn a_breach_names_the_figure_its_ceiling_bounds_over_the_whole_tree() {
        walk(
            "a written plugin's",
            Ceiling::WRITTEN,
            &[
                (
                    0,
                    &[((7, 1), (2 << 30) + 1, own(0))],
                    Some("ceiling: memory 2.0 GiB past 2 GiB"),
                ),
                (
                    0,
                    &[((7, 1), 1, own(240_001))],
                    Some("ceiling: 240 s of CPU in 60 s"),
                ),
            ],
        );
        let seen = (4 << 30) + (3 << 30) / 10;
        let resident = |key| {
            let mut cpu = own(0);
            cpu.resident = true;
            (key, 3 << 30, cpu)
        };
        walk(
            "a sidecar's",
            Ceiling::SIDECAR,
            &[
                (
                    0,
                    &[((7, 1), seen, own(0))],
                    Some("ceiling: memory 4.3 GiB past 4 GiB"),
                ),
                (
                    0,
                    &[
                        resident((1, 1)),
                        resident((2, 1)),
                        ((3, 1), 1 << 30, own(0)),
                    ],
                    Some(
                        "ceiling: memory 7.0 GiB past 4 GiB (resident size counted for 2 processes)",
                    ),
                ),
            ],
        );
        let hours: Vec<[Seen; 1]> = (1..=60)
            .map(|s| [((7, 1), 4 << 30, own(3_600_000 * s))])
            .collect();
        let past = [((7, 1), (4 << 30) + 1, own(0))];
        let mut steps: Vec<(u64, &[Seen], Option<&str>)> = (0..)
            .zip(&hours)
            .map(|(s, tree)| (s, &tree[..], None))
            .collect();
        steps.push((60, &past[..], Some("ceiling: memory 4.0 GiB past 4 GiB")));
        walk(
            "a sidecar's, an hour of CPU each second for a minute, then a byte more",
            Ceiling::SIDECAR,
            &steps,
        );
        let half = 50 << 20;
        walk(
            "two halves, then a byte more",
            SMALL,
            &[
                (0, &[((1, 1), half, own(0)), ((2, 1), half, own(0))], None),
                (
                    1,
                    &[((1, 1), half, own(0)), ((2, 1), half + 1, own(0))],
                    Some("ceiling: memory 100.0 MiB past 100 MiB"),
                ),
            ],
        );
        assert_eq!(size(256 << 20), "256 MiB");
        assert_eq!(size(1000), "1000 bytes");
    }

    #[test]
    fn a_trees_cpu_counts_once_and_within_the_window_alone() {
        let past = Some("ceiling: 2 s of CPU in 10 s");
        let walks: &[(&str, Walk<'_>)] = &[
            (
                "within the window alone",
                &[
                    // 1.5 s, then 1 s more eleven seconds on: the first has left the window.
                    (0, &[((1, 1), 0, own(1500))], None),
                    (11, &[((1, 1), 0, own(2500))], None),
                    // 1.1 s more within it: 2.1 s in 10 s.
                    (12, &[((1, 1), 0, own(3600))], past),
                ],
            ),
            (
                "all a child spent, and of a gone one nothing more",
                &[
                    (0, &[((1, 1), 0, own(900)), ((2, 1), 0, own(900))], None),
                    // The child is gone: its 900 ms stay spent, nothing is taken back.
                    (1, &[((1, 1), 0, own(1000))], None),
                    // A new child under the gone one's pid counts from nothing: 1.8 + 0.1 + 0.201 s.
                    (2, &[((1, 1), 0, own(1000)), ((2, 5), 0, own(201))], past),
                ],
            ),
            (
                "a reaped child's past what was counted of it",
                &[
                    (0, &[((1, 1), 0, and(0, 0)), ((2, 1), 0, and(900, 0))], None),
                    // Reaped at 1 s: 100 ms past the 900 counted, not its 1 s again.
                    (1, &[((1, 1), 0, and(0, 1000))], None),
                    // Children never sampled, 999 ms of them: 1.999 s.
                    (2, &[((1, 1), 0, and(0, 1999))], None),
                    (3, &[((1, 1), 0, and(0, 2001))], past),
                ],
            ),
            (
                "a child gone before its reaper is seen to take it in",
                &[
                    (0, &[((1, 1), 0, and(0, 0)), ((2, 1), 0, and(900, 0))], None),
                    // The child gone, its reaper read before it waited for it.
                    (1, &[((1, 1), 0, and(0, 0))], None),
                    (2, &[((1, 1), 0, and(0, 1000))], None),
                    (3, &[((1, 1), 0, and(0, 1999))], None),
                    (4, &[((1, 1), 0, and(0, 2001))], past),
                ],
            ),
            (
                "a reaped count not read stays as it was",
                &[
                    (0, &[((1, 1), 0, and(0, 500))], None),
                    (1, &[((1, 1), 0, own(0))], None),
                    // 1.5 s more, not 2 s: 2 s in all.
                    (2, &[((1, 1), 0, and(0, 2000))], None),
                    (3, &[((1, 1), 0, and(0, 2001))], past),
                ],
            ),
        ];
        for (case, steps) in walks {
            walk(case, SMALL, steps);
        }
    }

    /// The stop condition's question, asked of this OS: `sysinfo` sees a grandchild.
    #[cfg(unix)]
    #[test]
    fn heavy_the_tree_holds_a_grandchild() {
        use std::os::unix::process::CommandExt;

        use taji_types::testing::until;
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "/bin/sh -c 'sleep 60; :'; :"])
            .process_group(0)
            .spawn()
            .unwrap();
        let root = Pid::from_u32(child.id());
        let mut system = System::new().unwrap();
        let what = ProcessRefreshKind::nothing().without_tasks();
        until("sh, sh and sleep in one tree", || {
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
            tree(&system, root).len() == 3
        });
        let group = i32::try_from(child.id()).unwrap();
        // SAFETY: kill(2) on the group this test made, the sh, sh and sleep it started.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
        child.wait().unwrap();
    }

    /// A root left in its starter's group leads none: a process started
    /// after it in that group, not its descendant, is not its tree.
    #[cfg(unix)]
    #[test]
    fn a_root_that_leads_no_group_is_its_tree_alone() {
        let sleep = || {
            std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .unwrap()
        };
        let (mut root, mut sibling) = (sleep(), sleep());
        let mut system = System::new().unwrap();
        let what = ProcessRefreshKind::nothing().without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
        let seen: Vec<u32> = (tree(&system, Pid::from_u32(root.id())).iter())
            .map(|&((pid, _), _, _)| pid)
            .collect();
        for child in [&mut root, &mut sibling] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert_eq!(seen, [root.id()]);
    }

    /// A file a parent and its child both map and read, as each of Chrome's
    /// processes maps its framework: resident in each, counted once at most.
    #[cfg(unix)]
    #[test]
    fn heavy_a_mapping_a_parent_and_child_share_counts_once_at_most() {
        use std::io::Write;
        use std::os::fd::AsRawFd;

        use taji_types::testing::until;
        const SHARED: usize = 256 << 20;
        /// Ends the group the parent leads, its child in it, however the test ends.
        struct Group(i32);
        impl Drop for Group {
            fn drop(&mut self) {
                // SAFETY: kill(2) on the group this test made, and waitpid(2) on its leader, this test's child.
                unsafe {
                    libc::kill(-self.0, libc::SIGKILL);
                    libc::waitpid(self.0, std::ptr::null_mut(), 0);
                }
            }
        }
        let mut file = tempfile::tempfile().unwrap();
        for _ in 0..SHARED >> 20 {
            file.write_all(&[1; 1 << 20]).unwrap();
        }
        // SAFETY: a fresh read-only shared mapping of a file this test wrote, of its length.
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SHARED,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        assert_ne!(map, libc::MAP_FAILED);
        let touch = || {
            for at in (0..SHARED).step_by(4096) {
                // SAFETY: `at` is within the mapping, which is readable.
                unsafe { std::ptr::read_volatile(map.cast::<u8>().add(at)) };
            }
        };
        // SAFETY: the forked child allocates nothing and calls only fork(2),
        // setpgid(2) and pause(2) besides reading the mapping.
        let root = unsafe { libc::fork() };
        assert!(root >= 0);
        if root == 0 {
            // SAFETY: setpgid(2) on itself, to lead the group the test ends.
            unsafe { libc::setpgid(0, 0) };
            touch();
            // SAFETY: as the first fork; the grandchild runs the same code from here.
            unsafe { libc::fork() };
            touch();
            loop {
                // SAFETY: pause(2) waits for the test's SIGKILL and touches no memory.
                unsafe { libc::pause() };
            }
        }
        // SAFETY: setpgid(2) on this test's child, as it does itself.
        unsafe { libc::setpgid(root, root) };
        let _group = Group(root);
        let root = Pid::from_u32(u32::try_from(root).unwrap());
        let mut system = System::new().unwrap();
        until(
            "the parent and its child each hold the file resident",
            || {
                refresh(&mut system);
                let tree = tree(&system, root);
                tree.len() == 2
                    && (tree.iter()).all(|&((pid, _), _, _)| {
                        (system.process(Pid::from_u32(pid)))
                            .is_some_and(|p| p.memory() > SHARED as u64 * 9 / 10)
                    })
            },
        );
        let counted: u64 = (tree(&system, root).iter())
            .map(|&(_, bytes, _)| bytes)
            .sum();
        // SAFETY: the mapping this test made, which nothing reads now.
        unsafe { libc::munmap(map, SHARED) };
        assert!(
            counted < SHARED as u64 * 3 / 2,
            "{} MiB counted for {} MiB shared",
            counted >> 20,
            SHARED >> 20
        );
    }

    /// A shell whose children each burn some 10 ms and are reaped long before
    /// a sample sees them: about a third of a core, sampled almost never.
    #[cfg(target_os = "linux")]
    #[test]
    fn heavy_children_reaped_between_samples_count() {
        use std::os::unix::process::CommandExt;
        let busy = "while :; do ( i=0; while [ $i -lt 3000 ]; do i=$((i+1)); done ); done";
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", busy])
            .process_group(0)
            .spawn()
            .unwrap();
        let (kill, killed) = mpsc::channel();
        let ceiling = Ceiling {
            cpu: Some(CpuWindow {
                s: 1,
                window: Duration::from_secs(10),
            }),
            ..SMALL
        };
        let sampler = Sampler::start(child.id(), ceiling, kill);
        let breached = killed.recv_timeout(Duration::from_secs(20));
        let group = i32::try_from(child.id()).unwrap();
        // SAFETY: kill(2) on the group this test made, the shell and its subshell.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
        child.wait().unwrap();
        assert!(breached.is_ok(), "no breach in 20 s");
        assert_eq!(sampler.breach(), Some("ceiling: 1 s of CPU in 10 s".into()));
    }

    #[test]
    fn a_written_plugin_alone_runs_under_the_ceiling() {
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let toml = "id = \"w\"\nname = \"W\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"bin\"]\n";
        std::fs::write(code.path().join("bin"), "").unwrap();
        let manifest = taji_plugin::Manifest::try_parse(toml).unwrap();
        let program = code.path().join("bin");
        let ceiling = |kind| {
            let python = Err(String::new());
            let home = state.path().join("w");
            crate::spec(
                code.path(),
                &program,
                &manifest,
                &python,
                kind,
                state.path(),
                home,
            )
            .unwrap()
            .ceiling
        };
        assert_eq!(
            ceiling(Kind::Written { version: 1 }),
            Some(Ceiling::WRITTEN)
        );
        for kind in [Kind::Dev, Kind::Installed, Kind::Bundled] {
            assert_eq!(ceiling(kind), None, "{kind:?}");
        }
    }
}
