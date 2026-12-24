#!/usr/bin/env python3
"""release.yml keeps the signing keys out of the build, no run: `python3 release_test.py`. A job that runs a
toolchain (whose build scripts and packages are third-party code) holds no environment, id-token or secret but the
compile cache's, and a job that holds one runs no toolchain; only runs on main write that cache; only a verified tag on main whose commit passed
every part of platforms.yml is signed, from those runs' packages, and attested on a push alone; the app is notarized and stapled before the image carries it."""
import io, json, os, re, subprocess, sys, tarfile, tempfile, textwrap, unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parents[4] / ".github/workflows"
PACKAGES = ("package-macos", "package-linux", "package-windows")
PARTS = ("macos-tests", "macos-package", "rest")
PART = re.compile(r"(?m)^    if: \$\{\{ (?:.* && )?contains\(fromJSON\('\[\"all\", \"([\w-]+)\"\]'\), inputs\.part \|\| 'all'\) \}\}$")
PACKAGE = Path(__file__).with_name("package.sh")
TOOLCHAIN = re.compile(r"(^|[\s;&|(])(cargo|rustup|pnpm|npm|npx|node|bun|bunx|go|uv|uvx|make)(\s|$)"
                       r"|package\.sh \w+( build)?\s*$")
SETUP = re.compile(r"uses: (jdx/mise-action|astral-sh/setup-uv|actions/setup-\w+)@")
PRIVILEGE = re.compile(r"^\s+environment:|id-token: write|\$\{\{ *secrets\.", re.M)
# The bucket's key: main's writes it, from an environment GitHub gives to no other ref, and every other ref's reads it.
CACHE_KEY = re.compile(r"(?m)^    environment: \*main-cache\n|^ +(?:SCCACHE_BUCKET|AWS_ACCESS_KEY_ID|AWS_SECRET_ACCESS_KEY): \$\{\{ secrets\.SCCACHE_S3_(?:KEY_ID|SECRET)\b.*\n")


def read(workflow):
    """Each job's text, its aliased steps written out."""
    text = (WORKFLOWS / workflow).read_text()
    anchors = {m[1]: m[2] for m in re.finditer(r"(?ms)^      - &([\w-]+)\n        (.*?)(?=^      - |^      #|^  \S|^\n|\Z)", text)}
    text = re.sub(r"(?m)^      - \*([\w-]+)\n", lambda m: f"      - {anchors[m[1]]}", text)
    text = re.sub(r"(?m)^      - &[\w-]+\n        ", "      - ", text)
    return dict(re.findall(r"(?ms)^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", text.split("\njobs:\n", 1)[1]))


def jobs():
    """release.yml's jobs, and platforms.yml's that build what it signs."""
    platforms = read("platforms.yml")
    return {**read("release.yml"), **{name: platforms[name] for name in PACKAGES}}


def commands(job):
    """Each `run:` line, a block scalar's lines included, comments dropped."""
    out, block = [], None
    for line in job.splitlines():
        indent = len(line) - len(line.lstrip())
        if block is not None and (indent > block or not line.strip()):
            out.append(line.strip())
            continue
        block = None
        m = re.match(r"\s*(- )?run: ?(.*)", line)
        if m:
            if m[2].startswith(("|", ">")):
                block = indent + (2 if m[1] else 0)
            else:
                out.append(m[2])
    return [c for c in out if c and not c.startswith("#")]


def held(job):
    """What the job is trusted with besides the compile cache's key, None for nothing."""
    found = PRIVILEGE.search(CACHE_KEY.sub("", job))
    return found and found[0].strip()


def builds(job):
    return bool(SETUP.search(job)) or any(TOOLCHAIN.search(c) for c in commands(job))


def steps(job):
    return re.split(r"(?m)^      - ", job)[1:]


def part_of(job):
    """The one part of platforms.yml, besides `all`, that runs the job; None where its `if` names none."""
    named = PART.search(job)
    return named and named[1]


def checked(*runs):
    """check's step over platforms.yml's passed runs, newest first, each (id, title[, branch]): its outputs, or its refusal."""
    step = next(s for s in steps(read("release.yml")["check"]) if "id: runs\n" in s)
    listed = ", ".join('{"id": %d, "display_title": "%s", "head_branch": "%s", "head_repository": {"full_name": "TajiAI/Taji"}}'
                       % (*run, "main")[:3] for run in runs)
    with tempfile.TemporaryDirectory() as tmp:
        gh, output = Path(tmp, "gh"), Path(tmp, "output")
        gh.write_text('#!/bin/sh\ncase "$2" in */ci.yml/*) runs=$CI ;; */platforms.yml/*) runs=$PLATFORMS ;; esac\necho "$runs" | jq -r "$4"\n')
        gh.chmod(0o755)
        output.touch()
        env = {"PATH": f"{tmp}:{os.environ['PATH']}", "REPO": "TajiAI/Taji", "GITHUB_SHA": "a", "GITHUB_OUTPUT": str(output),
               "CI": '{"workflow_runs": [{"id": 1, "display_title": "a commit", "head_branch": "main", "head_repository": {"full_name": "TajiAI/Taji"}}]}',
               "PLATFORMS": f'{{"workflow_runs": [{listed}]}}'}
        ran = subprocess.run(("bash", "-eo", "pipefail", "-c", textwrap.dedent(step.split("run: |\n", 1)[1])), env=env, capture_output=True, text=True)
        return dict(line.split("=") for line in output.read_text().splitlines()) if ran.returncode == 0 else ran.stdout + ran.stderr


def packages(built, files):
    """check's step over one run's package jobs, each (job, attempt, conclusion, digest noticed), and files, each (id, name, digest): its outputs, or its refusal."""
    step = next(s for s in steps(read("release.yml")["check"]) if "id: packages\n" in s)
    with tempfile.TemporaryDirectory() as tmp:
        gh, output = Path(tmp, "gh"), Path(tmp, "output")
        gh.write_text("""#!/bin/sh
while [ $# -gt 1 ]; do case "$1" in repos/*) path=$1 ;; esac; shift; done
case "$path" in
  */jobs\\?*) printf '%s' "$JOBS" ;;
  */check-runs/*) id=${path#*/check-runs/}; printf '%s' "$NOTICES" | jq ".[${id%/*}]" ;;
  */artifacts\\?name=*) name=${path#*name=}; printf '%s' "$FILES" | jq --arg name "${name%%&*}" '.artifacts |= map(select(.name == $name))' ;;
esac | jq -r "$1"
""")
        gh.chmod(0o755)
        output.touch()
        env = {"PATH": f"{tmp}:{os.environ['PATH']}", "REPO": "TajiAI/Taji", "GITHUB_OUTPUT": str(output), "MACOS": "1", "REST": "1",
               "JOBS": json.dumps({"jobs": [{"id": n, "name": job, "run_attempt": attempt, "conclusion": conclusion} for n, (job, attempt, conclusion, _) in enumerate(built)]}),
               "NOTICES": json.dumps([[{"title": "package", "message": digest}] if digest else [] for *_, digest in built]),
               "FILES": json.dumps({"artifacts": [{"id": n, "name": name, "digest": f"sha256:{digest}", "expired": False} for n, name, digest in files]})}
        ran = subprocess.run(("bash", "-e", "-c", textwrap.dedent(step.split("run: |\n", 1)[1])), env=env, capture_output=True, text=True)
        return dict(line.split("=") for line in output.read_text().splitlines()) if ran.returncode == 0 else ran.stdout + ran.stderr


def deb_files(*more, profile=b"profile", left_out=None):
    """deb_files.py over a package.sh .deb's files and `more`, each (name, type, link, mode, uid): what it refuses."""
    entries = [("./opt/Taji/", tarfile.DIRTYPE, "", 0o755), ("./opt/Taji/resources/bin/taji", tarfile.REGTYPE, "", 0o755), ("./etc/apparmor.d/taji-window", tarfile.REGTYPE),
               ("./usr/share/applications/taji.desktop", tarfile.REGTYPE), ("./usr/share/icons/hicolor/512x512/apps/taji.png", tarfile.REGTYPE),
               ("./usr/bin/taji", tarfile.SYMTYPE, "/opt/Taji/resources/bin/taji", 0o777)]
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode="w", format=tarfile.GNU_FORMAT) as tar:
        for entry in [entry for entry in entries if entry[0] != left_out] + list(more):
            name, kind, link, mode, uid = (*entry, *("", 0o644, 0)[len(entry) - 2:])
            member = tarfile.TarInfo(name)
            member.type, member.linkname, member.mode, member.uid, member.uname, member.gname = kind, link, mode, uid, "root", "root"
            member.size = len(profile) if kind == tarfile.REGTYPE else 0
            tar.addfile(member, io.BytesIO(profile) if member.size else None)
    with tempfile.NamedTemporaryFile() as committed:
        committed.write(b"profile")
        committed.flush()
        ran = subprocess.run((sys.executable, "-I", str(PACKAGE.with_name("deb_files.py")), committed.name), input=packed.getvalue(), capture_output=True)
    assert not ran.stderr and ran.returncode == bool(ran.stdout), ran
    return ran.stdout.decode()


class Release(unittest.TestCase):
    def test_no_job_both_builds_and_holds_a_key(self):
        for name, job in jobs().items():
            with self.subTest(job=name):
                self.assertFalse(builds(job) and held(job), f"{name} runs a toolchain and holds `{held(job)}`")

    def test_each_platform_builds_unprivileged_and_signs_apart(self):
        steps = {(c, bool(held(job))) for job in jobs().values() for c in commands(job)}
        for os in ("mac", "windows"):
            for step, privileged in (("build", False), ("sign", True)):
                with self.subTest(os=os, step=step):
                    run = f"bash engine/crates/taji/scripts/package.sh {os} {step}"
                    self.assertTrue((run, privileged) in steps, f"no {'' if privileged else 'un'}privileged job runs `{run}`")
        self.assertIn(("bash engine/crates/taji/scripts/package.sh linux build", False), steps, "no unprivileged job builds the .deb")

    def test_the_signing_key_is_imported_unexportable(self):
        imports = [c for job in jobs().values() for c in commands(job) if c.startswith("security import")]
        self.assertTrue(imports)
        for c in imports:
            self.assertRegex(c, r"(^|\s)-x(\s|$)")

    def test_only_main_writes_the_cache_a_package_compiles_through(self):
        for workflow in ("ci.yml", "platforms.yml"):
            text = (WORKFLOWS / workflow).read_text()
            self.assertEqual(text.count("    environment: &main-cache\n      name: ${{ github.ref == 'refs/heads/main' && 'main-cache' || '' }}\n      deployment: false\n"), 1, workflow)
            for name, job in read(workflow).items():
                with self.subTest(job=f"{workflow} {name}"):
                    self.assertEqual("sccache --start-server" in job, bool(re.search(r"(?m)^    environment: [&*]main-cache$", job)))
        for name in PACKAGES:
            job = jobs()[name]
            with self.subTest(job=name):
                self.assertIn("sccache --start-server", job)
                # An Actions cache entry can be written by any job on main, and three packages' would fill the repository's 10 GB.
                self.assertNotRegex(job, r"rust-cache@|actions/cache")

    def test_no_job_runs_whatever_a_tools_newest_release_is(self):
        # Beside the bucket's write key, a tool nobody reviewed could put its own code in a package.
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            with self.subTest(workflow=path.name):
                self.assertEqual(len(re.findall(r"uses: jdx/mise-action@", text)), len(re.findall(r'uses: jdx/mise-action@.*\n +with:\n +version: "[\d.]+"\n', text)))
                self.assertNotRegex(text, r"choco install (?!\S+ --version=[\d.]+ -y)")

    def test_the_linux_package_holds_nothing_else_that_runs_as_root(self):
        step = (WORKFLOWS / "release.yml").read_text().split("The root-run files are the commit's\n", 1)[1].split("uses:", 1)[0]
        self.assertIn('= "conffiles control postinst prerm" ]', step)
        self.assertIn('dpkg-deb --fsys-tarfile "$deb" | python3 -I engine/crates/taji/scripts/deb_files.py window/linux/apparmor\n', step)
        file, link, hard, device = tarfile.REGTYPE, tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.CHRTYPE
        profile, taji = "./etc/apparmor.d/taji-window", "./opt/Taji/resources/bin/taji"
        self.assertEqual(deb_files(), "")
        for why, entry in (
            ("is not one package.sh lays", ("./etc/cron.d/x", file)),
            ("is not one package.sh lays", ("./etc/cron.d/x ./opt/Taji/x", file)),
            ("is no file, directory or symbolic link", ("./etc/cron.d/x", hard, taji)),
            ("is no file, directory or symbolic link", ("./opt/Taji/sda", device)),
            ("is a link to ./opt/Taji/x", ("./etc/cron.d/x", link, "./opt/Taji/x")),
            ("is a link to /etc/cron.d", ("./opt/Taji/x", link, "/etc/cron.d")),
            ("climbs", ("./opt/Taji/../../etc/cron.d/x", file)),
            ("has mode 4755", ("./opt/Taji/chrome-sandbox", file, "", 0o4755)),
            ("has mode 777", ("./opt/Taji/x", tarfile.DIRTYPE, "", 0o777)),
            ("is not root's", ("./opt/Taji/x", file, "", 0o644, 1000)),
            ("is there twice", (profile, file)),
        ):
            with self.subTest(entry=entry):
                self.assertEqual(deb_files(entry), f"::error::{entry[0]} {why}\n")
        self.assertEqual(deb_files(profile=b"another"), f"::error::{profile} is not the commit's\n")
        self.assertEqual(deb_files(left_out=profile), f"::error::{profile} is missing\n")

    def test_no_commit_rebuilds_the_cached_c_crates(self):
        # cc-rs rebuilds DuckDB and every other C crate when SOURCE_DATE_EPOCH changes: the commit's time once cost each package 20 minutes.
        self.assertEqual(re.findall(r"(?m)^\s*export SOURCE_DATE_EPOCH=(.*)$", PACKAGE.read_text()), ["0"])

    def test_the_linux_package_runs_on_the_oldest_system_promised(self):
        job = jobs()["package-linux"]
        self.assertRegex(job, r"(?m)^    runs-on: ubuntu-24\.04$")
        self.assertRegex(job, r"debian:13 bash -euc '.*taji --version'")

    def test_a_package_opens_what_the_last_release_saved(self):
        job = jobs()["package-linux"]
        self.assertRegex(job, r"releases/latest/download/Taji-linux-x64\.deb\n")
        self.assertRegex(job, r'SAVED_BY="\$RUNNER_TEMP/last/\S+/taji" KERNEL="\$PWD/target/Taji-linux-x64/\S+/taji" \\\n +bash \S+/desk_gate\.sh')

    def test_each_job_of_platforms_runs_in_one_part(self):
        text, platforms = (WORKFLOWS / "platforms.yml").read_text(), read("platforms.yml")
        self.assertEqual(re.findall(r"(?m)^        options: \[(.*)\]$", text), [", ".join(("all", *PARTS))])
        # check and tag.sh read a run's part from its name.
        self.assertEqual(re.findall(r"(?m)^run-name: (.*)$", text), ["platforms (${{ inputs.part || 'all' }})"])
        for name, job in platforms.items():
            with self.subTest(job=name):
                self.assertIn(part_of(job), PARTS, f"{name} is not in one part")
                # A job waiting on another part's would be skipped, and its run pass without it, but for `!cancelled()`.
                for need in re.findall(r"[\w-]+", "".join(re.findall(r"(?m)^    needs: (.*)$", job))):
                    if "!cancelled()" not in job.split("    steps:")[0]:
                        self.assertEqual(part_of(platforms[need]), part_of(job), f"{name} waits on {need}, of another part")
        self.assertEqual({part_of(job) for job in platforms.values()}, set(PARTS))
        self.assertRegex(platforms["test-macos"], r"(?m)^    needs: \[macos-due, package-macos\]$", "a run asks for two macOS runners at once")
        self.assertRegex(platforms["package-macos"], r"(?m)^    needs: macos-due$", "the nightly asks for a Mac while a release runs")

    def test_check_requires_every_part(self):
        parts = [(10 + n, f"platforms ({part})") for n, part in enumerate(PARTS)]
        self.assertEqual(checked(*parts), {"macos-tests": "10", "macos-package": "11", "rest": "12"})
        self.assertEqual(checked((9, "platforms (all)")), dict.fromkeys(PARTS, "9"))
        self.assertEqual(checked((20, "platforms (rest)"), (9, "platforms (all)"), *parts), {"macos-tests": "9", "macos-package": "9", "rest": "20"})
        for run, part in zip(parts, PARTS):
            with self.subTest(missing=part):
                others = [r for r in parts if r != run]
                for refusal in (checked(*others), checked(*others, (*run, "a-branch"))):
                    self.assertIn(f"passed {part} on a: gh workflow run platforms.yml --ref main -f part={part}\n", refusal)

    def test_only_a_checked_commits_tested_packages_are_signed(self):
        all_jobs = jobs()
        for name, os in (("mac-sign", "macos"), ("windows-sign", "windows"), ("linux-attest", "linux")):
            with self.subTest(job=name):
                self.assertRegex(all_jobs[name], r"(?m)^    needs: check$", f"{name} does not wait for check")
                fetched = next(s for s in steps(all_jobs[name]) if "Fetch the package by its id and digest" in s)
                self.assertIn(f"PACKAGE: ${{{{ needs.check.outputs.package-{os} }}}}\n", fetched)
                self.assertIn('echo "${PACKAGE#* }  $FILE" | shasum -a 256 -c -\n', fetched)
                package = re.search(r"(?m)^          FILE: target/(.*)$", fetched)[1]
                built = steps(all_jobs[f"package-{os}"])
                uploaded = next(n for n, s in enumerate(built) if "id: uploaded\n" in s)
                self.assertIn(f"path: target/{package}\n", built[uploaded], f"package-{os} does not upload {package}")
                self.assertIn('echo "::notice title=package::$DIGEST"\n', built[uploaded + 1], f"package-{os} does not publish its digest")
                run = {"macos-package": "MACOS", "rest": "REST"}[part_of(all_jobs[f"package-{os}"])]
                self.assertIn(f"${run} package-{os} {package}\n", all_jobs["check"])
        for name in read("release.yml"):
            self.assertFalse(builds(all_jobs[name]) and name != "windows-smoke", f"{name} runs a toolchain")
        check = "\n".join(commands(all_jobs["check"]))
        for what in ("merge-base --is-ancestor", "tag -v", "gpg.minTrustLevel=fully", "origin/main:.github/allowed_signers",
                     "[workspace.package]", "package.json", "CHANGELOG.md", "passed ci.yml", "passed platforms.yml",
                     "head_sha=$GITHUB_SHA", ".head_repository.full_name == env.REPO", '.head_branch == "main"'):
            self.assertIn(what, check, f"check does not run `{what}`")

    def test_a_package_is_the_one_its_passed_job_built(self):
        mac, deb, windows = names = ("Taji-mac-unsigned.tar", "Taji-linux-x64.deb.unattested", "Taji-windows-unsigned.tar")
        a, b, c, d, e = digests = [letter * 64 for letter in "abcde"]
        built = [(job, 1, "success", digest) for job, digest in zip(PACKAGES, digests)]
        files = [(10 + n, name, digest) for n, (name, digest) in enumerate(zip(names, digests))]
        first = {"package-macos": f"10 {a}", "package-linux": f"11 {b}", "package-windows": f"12 {c}"}
        self.assertEqual(packages(built, files), first)
        # A rerun of one job lists the others again, with no notice. Its file has a lower id than the failed attempt's, as GitHub gave one on 2026-12-23.
        rerun = [built[0], ("package-linux", 1, "failure", b), built[2], ("package-macos", 2, "success", ""), ("package-linux", 2, "success", d), ("package-windows", 2, "success", "")]
        self.assertEqual(packages(rerun, [*files, (5, deb, d)]), {**first, "package-linux": f"5 {d}"})
        # Another job replaced it.
        self.assertIn(f"holds no {windows} that a passed package-windows built ({c})", packages(built, [*files[:2], (13, windows, e)]))
        self.assertIn(f"holds no {mac} that a passed package-macos built (no digest)", packages([("package-macos", 1, "failure", a), *built[1:]], files))
        # A build script can write notices of its own: this one named another job's package.
        for noticed in (f'" or true or "\npackage-macos=99 {e}\nx=', f"{c}\n{e}", f"{c} x"):
            with self.subTest(noticed=noticed):
                self.assertIn("package-windows of run 1 noticed no one digest", packages([*built[:2], ("package-windows", 1, "success", noticed)], files))

    def test_a_push_to_main_runs_every_test(self):
        # release.yml and tag.sh take that run's pass; on 2026-12-22 one passed on a commit nothing had tested, for it only built.
        ci = read("ci.yml")
        self.assertIn('[ -n "$PR" ] || { everything; exit 0; }', commands(ci["changes"]))
        for name, job in ci.items():
            self.assertNotRegex(job, r"event_name != 'push'|EVENT_NAME\" != push|outputs\.warm", f"{name} leaves something out on a push")
        # changes.py sets `code` for everything, and for any `.rs`.
        self.assertRegex(ci["windows"], r"(?m)^    if: needs\.changes\.outputs\.code == 'true'$")
        self.assertNotRegex(read("platforms.yml")["clippy-windows"], "event_name")

    def test_ci_pass_names_each_job_and_fails_on_any_that_neither_passed_nor_was_skipped(self):
        script = textwrap.dedent(steps(read("ci.yml")["ci-pass"])[0].split("run: |\n", 1)[1])
        for result, passes in (("success", True), ("skipped", True), ("failure", False), ("cancelled", False)):
            with self.subTest(result=result):
                needs = json.dumps({"changes": {"result": "success", "outputs": {"filter": "a b"}}, "lint": {"result": result, "outputs": {}}})
                ran = subprocess.run(("bash", "-eo", "pipefail", "-c", script), env={"PATH": os.environ["PATH"], "NEEDS": needs}, capture_output=True, text=True)
                self.assertEqual((ran.stdout.splitlines(), ran.returncode == 0), (["changes: success", f"lint: {result}"], passes), ran.stderr)

    def test_what_turns_red_without_a_commit_gates_no_merge(self):
        # zizmor's online audits read GitHub's advisories: one on a pinned action would fail every pull request.
        offline = {name: "online-audits: false" in s for name in ("ci.yml", "advisories.yml") for job in read(name).values() for s in steps(job) if "zizmor-action@" in s}
        self.assertEqual(offline, {"ci.yml": True, "advisories.yml": False})

    def test_advisories_reads_every_lock_taji_ships_or_builds_from(self):
        listed = subprocess.run(("git", "ls-files", "*.lock", "*pnpm-lock.yaml", "*go.mod"), cwd=WORKFLOWS.parents[1], capture_output=True, text=True, check=True).stdout.split()
        text = (WORKFLOWS / "advisories.yml").read_text()
        # cargo-deny reads the root's and substrate/'s where it runs, any other workspace's by its directory.
        unread = [lock for lock in listed if lock not in ("Cargo.lock", "substrate/Cargo.lock") and not re.search(rf"[ :=]{re.escape(lock.removesuffix('/Cargo.lock'))}(/Cargo\.toml)?[ ;\n]", text)]
        # A tool pin, cargo-vet's audits, and two workspaces no one runs: a docs example and a test's fixture.
        self.assertEqual(unread, ["docs/plugins/examples/feature/toy/Cargo.lock", "mise.lock", "packages/taji-rs/tests/fixture/Cargo.lock", "substrate/supply-chain/imports.lock", "supply-chain/imports.lock"])

    def test_attestation_is_on_push_only(self):
        attests = [s for job in jobs().values() for s in steps(job) if "attest-build-provenance" in s]
        self.assertEqual(len(attests), 3)
        for s in attests:
            self.assertRegex(s, r"(?m)^        if: github\.event_name == 'push'$")

    def test_every_artifact_expires(self):
        for name, job in jobs().items():
            for s in steps(job):
                if "upload-artifact" in s:
                    self.assertRegex(s, rf"(?m)^          retention-days: {7 if name in PACKAGES else 1}$")

    def test_the_app_is_stapled_before_it_is_imaged(self):
        script = PACKAGE.read_text()
        staple_app = script.find('xcrun stapler staple "$APP"')
        image = script.find("diskutil image create")
        self.assertNotEqual(staple_app, -1, "package.sh never staples the app")
        self.assertLess(staple_app, image, "package.sh images the app before stapling it")

    def test_the_verify_step_checks_the_app_ticket_and_gatekeeper(self):
        verify = next(s for job in jobs().values() for s in steps(job) if "Verify the app's" in s)
        for what in ("xcrun stapler validate target/Taji.app", "spctl -a -vv -t exec target/Taji.app", "xcrun stapler validate target/Taji.dmg"):
            self.assertIn(what, verify)

    def test_the_linux_package_brings_every_tool_its_sandbox_needs(self):
        root = WORKFLOWS.parents[1]
        probe = re.search(r'\[("slirp4netns"[^\]]*)\]', (root / "engine/crates/taji-host/src/sandbox.rs").read_text())[1]
        depends = re.search(r"(?m)^Depends: (.*)", (root / "window/linux/control.in").read_text())[1].split(", ")
        for tool in ["bubblewrap", *re.findall(r'"(\w+)"', probe)]:
            self.assertIn({"ip": "iproute2"}.get(tool, tool), depends)


if __name__ == "__main__":
    unittest.main()
