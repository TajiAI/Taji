#!/usr/bin/env python3
"""release.yml keeps the signing keys out of the build, no run: `python3 release_test.py`. A job that runs a
toolchain (whose build scripts and packages are third-party code) holds no environment, id-token or secret, and a job
that holds one runs no toolchain; a package job reads no cache another job writes; only a verified tag on main whose commit passed
platforms.yml is signed, from that run's packages, and attested on a push alone; the app is notarized and stapled before the image carries it."""
import re, unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parents[4] / ".github/workflows"
PACKAGES = ("package-macos", "package-linux", "package-windows")
PACKAGE = Path(__file__).with_name("package.sh")
TOOLCHAIN = re.compile(r"(^|[\s;&|(])(cargo|rustup|pnpm|npm|npx|node|bun|bunx|go|uv|uvx|make)(\s|$)"
                       r"|package\.sh \w+( build)?\s*$")
SETUP = re.compile(r"uses: (jdx/mise-action|astral-sh/setup-uv|actions/setup-\w+)@")
PRIVILEGE = re.compile(r"^\s+environment:|id-token: write|\$\{\{ *secrets\.", re.M)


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


def builds(job):
    return bool(SETUP.search(job)) or any(TOOLCHAIN.search(c) for c in commands(job))


def steps(job):
    return re.split(r"(?m)^      - ", job)[1:]


class Release(unittest.TestCase):
    def test_no_job_both_builds_and_holds_a_key(self):
        for name, job in jobs().items():
            with self.subTest(job=name):
                held = PRIVILEGE.search(job)
                self.assertFalse(builds(job) and held is not None, f"{name} runs a toolchain and holds `{held and held[0].strip()}`")

    def test_each_platform_builds_unprivileged_and_signs_apart(self):
        steps = {(c, bool(PRIVILEGE.search(job))) for job in jobs().values() for c in commands(job)}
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

    def test_a_package_job_reads_no_cache_another_job_writes(self):
        everywhere = [(name, s) for w in ("ci.yml", "platforms.yml", "release.yml") for name, job in read(w).items() for s in steps(job)]
        for name in PACKAGES:
            job = jobs()[name]
            with self.subTest(job=name):
                self.assertNotRegex(job, r"(?i)sccache|actions/cache")
                for step in (s for s in steps(job) if "rust-cache@" in s):
                    self.assertIn(f"shared-key: {name}\n", step)
                    self.assertIn("save-if: ${{ github.ref == 'refs/heads/main' }}", step)
                    # Its C and C++ objects hold the image's headers, and package-windows' the SDK's: the key names both.
                    self.assertRegex(step, r"env-vars: ImageOS" + (" XWIN" if name == "package-windows" else "") + r"\n")
                    users = {n for n, s in everywhere if f"shared-key: {name}\n" in s}
                    self.assertEqual(users, {name}, f"another job shares {name}'s cache")

    def test_no_commit_rebuilds_the_cached_c_crates(self):
        # cc-rs rebuilds DuckDB and every other C crate when SOURCE_DATE_EPOCH changes: the commit's time once cost each package 20 minutes.
        self.assertEqual(re.findall(r"(?m)^\s*export SOURCE_DATE_EPOCH=(.*)$", PACKAGE.read_text()), ["0"])

    def test_the_linux_package_runs_on_the_oldest_system_promised(self):
        job = jobs()["package-linux"]
        self.assertRegex(job, r"(?m)^    runs-on: ubuntu-24\.04$")
        self.assertRegex(job, r"debian:13 bash -euc '.*taji --version'")

    def test_only_a_checked_commits_tested_packages_are_signed(self):
        all_jobs = jobs()
        for name, os in (("mac-sign", "macos"), ("windows-sign", "windows"), ("linux-attest", "linux")):
            with self.subTest(job=name):
                self.assertRegex(all_jobs[name], r"(?m)^    needs: check$", f"{name} does not wait for check")
                fetched = next(s for s in steps(all_jobs[name]) if "download-artifact" in s)
                self.assertIn("run-id: ${{ needs.check.outputs.run }}", fetched)
                package = re.search(r"(?m)^          name: (.*)$", fetched)[1]
                self.assertIn(f"path: target/{package}\n", all_jobs[f"package-{os}"], f"no package-{os} uploads {package}")
        for name in read("release.yml"):
            self.assertFalse(builds(all_jobs[name]) and name != "windows-smoke", f"{name} runs a toolchain")
        check = "\n".join(commands(all_jobs["check"]))
        for what in ("merge-base --is-ancestor", "tag -v", "gpg.minTrustLevel=fully", "origin/main:.github/allowed_signers",
                     "[workspace.package]", "package.json", "CHANGELOG.md", "passed ci.yml", "passed platforms.yml",
                     "head_sha=$GITHUB_SHA", ".head_repository.full_name == env.REPO", '.head_branch == "main"'):
            self.assertIn(what, check, f"check does not run `{what}`")

    def test_a_push_to_main_runs_every_test(self):
        # release.yml and tag.sh take that run's pass; on 2026-12-22 one passed on a commit nothing had tested, for it only built.
        ci = read("ci.yml")
        self.assertIn('[ -n "$PR" ] || { everything; exit 0; }', commands(ci["changes"]))
        for name, job in ci.items():
            self.assertNotRegex(job, r"event_name != 'push'|EVENT_NAME\" != push|outputs\.warm", f"{name} leaves something out on a push")
        self.assertRegex(ci["windows"], r"(?m)^    if: github\.event_name == 'push'$")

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
