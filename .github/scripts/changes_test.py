import glob
import importlib.util
import json
import os
import re
import unittest

spec = importlib.util.spec_from_file_location("changes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "changes.py"))
changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changes)
members, dependents, suites = changes.members, changes.dependents, changes.suites

PACKAGES = members()
GRAPH = dependents()
INCLUDES = changes.included(PACKAGES)
EVERY_SHARD = changes.shards()
DOCS_SHARD = changes.shards(["taji-docs"])
EVERYTHING = {"rust": True, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": True, "ts": True, "docs": True, "gates": True, "workspaces": True, "code": True, "sidecar": True}
DOCS_TEST = "binary_id(taji-docs::docs) | binary_id(taji-docs::legacy_words)"
SOURCE_SCAN = "binary_id(taji-bun::checkout)"
FIXTURE_TEST = "(binary_id(taji) & test(=wire::fixture::the_wire_fixture_is_the_kernels))"


def run(*paths):
    return suites(list(paths), PACKAGES, GRAPH, INCLUDES)


def groups(shards):
    out = {}
    for entry in json.loads(shards):
        out.setdefault(entry["crates"], []).append(entry)
    return out


class Suites(unittest.TestCase):
    maxDiff = None

    def test_the_workspace_members_are_read_with_their_package_names(self):
        self.assertEqual(PACKAGES["engine/crates/taji/"], "taji")
        self.assertEqual(PACKAGES["plugins/discord/"], "taji-discord")

    def test_a_plugin_change_tests_that_plugin_and_what_depends_on_it(self):
        self.assertEqual(
            run("plugins/discord/src/lib.rs"),
            {"rust": True, "filter": f"{SOURCE_SCAN} | {DOCS_TEST} | rdeps(taji-discord)", "scope": "-p taji -p taji-bun -p taji-discord -p taji-docs -p taji-open", "shards": changes.shards(["taji", "taji-bun", "taji-discord", "taji-docs", "taji-open"], ["taji", "taji-open"]), "substrate": False, "ts": False, "docs": False, "gates": False, "workspaces": False, "code": True, "sidecar": False},
        )

    def test_any_rust_source_runs_the_checkout_scan(self):
        # It greps every `.rs` for `env!("CARGO_MANIFEST_DIR")`; a test file outside taji-bun's dependents once slipped one past it.
        result = run("engine/crates/taji-open/tests/headless/generative.rs")
        self.assertIn(SOURCE_SCAN, result["filter"])
        self.assertIn("-p taji-bun", result["scope"])

    def test_the_packages_are_every_transitive_dependent(self):
        self.assertEqual(GRAPH["taji-discord"], {"taji", "taji-open"})
        scope = run("engine/crates/taji-trading/src/lib.rs")["scope"].split()
        self.assertIn("taji-trading", scope)
        self.assertIn("taji-open", scope)
        self.assertNotIn("taji-discord", scope)

    def test_a_docs_page_runs_the_docs_test_alone(self):
        self.assertEqual(run("docs/guide/alerts.md"), {"rust": True, "filter": DOCS_TEST, "scope": "-p taji-docs", "shards": DOCS_SHARD, "substrate": False, "ts": False, "docs": True, "gates": False, "workspaces": False, "code": False, "sidecar": False})

    def test_a_gate_script_or_a_plugins_python_runs_the_gates(self):
        for path in ("engine/crates/taji/scripts/python_gate.sh", "engine/crates/taji/scripts/contend.py", "plugins/edgar/python/edgar_worker.py"):
            with self.subTest(path=path):
                self.assertTrue(run(path)["gates"])
        self.assertFalse(run("engine/crates/taji/src/lib.rs")["gates"])

    def test_a_plugin_readme_runs_the_docs_test_and_the_plugins_own(self):
        self.assertEqual(run("plugins/discord/README.md")["filter"], f"{DOCS_TEST} | rdeps(taji-discord)")

    def test_the_window_runs_typescript_and_the_docs_test_which_scans_it_for_variables(self):
        self.assertEqual(run("window/src/main.ts"), {"rust": True, "filter": DOCS_TEST, "scope": "-p taji-docs", "shards": DOCS_SHARD, "substrate": False, "ts": True, "docs": False, "gates": False, "workspaces": False, "code": False, "sidecar": False})

    def test_every_root_the_docs_test_scans_runs_it(self):
        for path in ("engine/crates/taji-open/src/main.rs", "plugins/echo/src/main.rs", "plugins/tailscale/src/lib.rs", "agent/src/mcp/stdio.ts", "schema/wire.json", "plugins/taji-gex/src/lib.rs"):
            with self.subTest(path=path):
                self.assertIn(DOCS_TEST, run(path)["filter"])

    def test_a_generated_wire_file_runs_the_fixture_test_that_writes_it(self):
        for path in ("docs/reference/coverage/yahoo.md", "schema/wire.json", "packages/wire/wire.ts", "engine/crates/taji/tests/fixtures/wire/quote.json"):
            with self.subTest(path=path):
                self.assertIn(FIXTURE_TEST, run(path)["filter"])

    def test_what_the_page_embeds_and_the_agent_run_the_kernels_tests_and_typescript(self):
        for path in ("ui/src/app.tsx", "packages/kit/button.tsx", "packages/plugin/state/bars.ts", "packages/wire/wire.ts", "plugins/chart/ui/plugin.tsx", "agent/src/mcp/stdio.ts"):
            with self.subTest(path=path):
                result = run(path)
                self.assertIn("rdeps(taji)", result["filter"])
                self.assertLessEqual({"taji", "taji-open"}, set(result["scope"].split()[1::2]))
                self.assertTrue(result["ts"])
        self.assertIn("rdeps(taji-tailscale)", run("ui/public/offline.html")["filter"])

    def test_every_member_is_built_by_one_group_of_shards_and_each_groups_slices_are_whole(self):
        built = []
        for entries in groups(EVERY_SHARD).values():
            self.assertEqual([(e["slice"], e["of"]) for e in entries], [(n + 1, len(entries)) for n in range(len(entries))])
            scope = entries[0]["scope"]
            self.assertEqual({e["scope"] for e in entries}, {scope})
            left_out = re.findall(r"--exclude (\S+)", scope)
            built += sorted(set(PACKAGES.values()) - set(left_out)) if scope.startswith("--workspace") else re.findall(r"-p (\S+)", scope)
        self.assertEqual(sorted(built), sorted(PACKAGES.values()))

    def test_a_narrowed_run_builds_what_it_reaches_and_slices_a_group_a_change_reaches(self):
        def built(path):
            return [(e["crates"], e["scope"], e["of"]) for e in json.loads(run(path)["shards"]) if e["slice"] == 1]

        for path in ("engine/crates/taji-trading/src/lib.rs", "plugins/discord/src/lib.rs", "docs/plugins/examples/strategy/strategy/src/lib.rs", "schema/wire.json"):
            crates = re.findall(r"-p (\S+)", " ".join(scope for _, scope, _ in built(path)))
            self.assertEqual(sorted(crates), re.findall(r"-p (\S+)", run(path)["scope"]), path)
        self.assertEqual(built("plugins/discord/src/lib.rs"), [("kernel", "-p taji", 2), ("app", "-p taji-open", 2), ("rest", "-p taji-bun -p taji-discord -p taji-docs", 1)])
        self.assertEqual(built("engine/crates/taji-open/src/main.rs"), [("app", "-p taji-open", 2), ("rest", "-p taji-bun -p taji-docs", 1)])
        # One named test of a group's crates, none of them reached: one slice.
        self.assertEqual(built("schema/wire.json"), [("kernel", "-p taji", 1), ("rest", "-p taji-docs", 1)])
        self.assertEqual(built("docs/guide/app.md"), [("rest", "-p taji-docs", 1)])

    def test_a_separate_workspace_runs_its_job_and_not_the_root_suite(self):
        for path in ("plugins/taji-gex/src/lib.rs", "plugins/taji-darkpool/Cargo.lock", "plugins/taji-orderflow/src/lib.rs", "docs/plugins/examples/sidecars/sidecars/src/main.rs"):
            with self.subTest(path=path):
                result = run(path)
                self.assertTrue(result["workspaces"])
                self.assertEqual(result["filter"], f"{SOURCE_SCAN} | {DOCS_TEST}" if path.endswith(".rs") else DOCS_TEST)
        # taji-host builds taji-sdk as a path dependency, which no member's rdeps names: the root runs in full.
        result = run("packages/taji-rs/src/lib.rs")
        self.assertTrue(result["workspaces"])
        self.assertEqual(result["scope"], "--workspace")

    def test_the_strategy_example_runs_its_workspace_and_the_tests_that_arm_a_copy_of_it(self):
        result = run("docs/plugins/examples/strategy/strategy/src/lib.rs")
        self.assertTrue(result["workspaces"])
        self.assertIn(changes.STRATEGY_TESTS, result["filter"].split(" | "))
        self.assertIn("-p taji-open", result["scope"])
        with open(os.path.join(changes.ROOT, "engine/crates/taji-open/tests/headless/strategies.rs"), encoding="utf-8") as f:
            self.assertIn(changes.STRATEGY_EXAMPLE.removesuffix("/strategy/*"), f.read())

    def test_the_wire_schema_runs_the_workspaces_whose_tests_read_it(self):
        # taji-rs's hub test holds each row's fields to schema/wire.json's columns.
        self.assertTrue(run("schema/wire.json")["workspaces"])

    def test_the_lockfile_toolchain_and_workflows_run_everything(self):
        for path in ("Cargo.lock", "rust-toolchain.toml", ".github/workflows/ci.yml", ".config/nextest.toml"):
            with self.subTest(path=path):
                self.assertEqual(run("docs/guide/app.md", path), EVERYTHING)

    def test_substrate_runs_its_workspace_and_the_root_in_full(self):
        self.assertEqual(run("substrate/taji-types/src/lib.rs"), {"rust": True, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": True, "ts": False, "docs": False, "gates": True, "workspaces": False, "code": True, "sidecar": False})

    def test_the_docs_site_runs_neither(self):
        self.assertEqual(run("docs-site/src/css/custom.css"), {"rust": False, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": False, "ts": False, "docs": True, "gates": False, "workspaces": False, "code": False, "sidecar": False})

    def test_a_plugins_manifest_runs_the_docs_site_and_its_rust_code_does_not(self):
        self.assertTrue(run("plugins/discord/taji.json")["docs"])
        self.assertFalse(run("plugins/discord/src/lib.rs")["docs"])

    def test_an_unknown_path_runs_both_in_full(self):
        self.assertEqual(run("somewhere/new.txt"), {"rust": True, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": False, "ts": True, "docs": True, "gates": True, "workspaces": False, "code": False, "sidecar": False})

    def test_the_templates_and_dependabot_run_nothing_but_the_always_on_jobs(self):
        idle = {"rust": False, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": False, "ts": False, "docs": False, "gates": False, "workspaces": False, "code": False, "sidecar": False}
        for path in (".github/pull_request_template.md", ".github/dependabot.yml", ".github/allowed_signers", ".github/ISSUE_TEMPLATE/bug.yml", ".github/ISSUE_TEMPLATE/config.md"):
            with self.subTest(path=path):
                self.assertEqual(run(path), idle)

    def test_the_readmes_images_run_the_docs_tests_alone(self):
        for path in (".github/readme/logo.svg", ".github/hero.gif", ".github/social.png"):
            with self.subTest(path=path):
                result = run(path)
                self.assertEqual((result["filter"], result["scope"], result["shards"]), (DOCS_TEST, "-p taji-docs", DOCS_SHARD))
                self.assertFalse(any(result[k] for k in ("ts", "docs", "gates", "code", "sidecar")))

    def test_a_script_an_always_on_job_tests_runs_the_docs_tests_alone(self):
        for name in changes.SCRIPTS_TESTED_ELSEWHERE:
            path = name.replace("*", "x")
            with self.subTest(path=path):
                result = run(path)
                self.assertEqual((result["filter"], result["scope"], result["shards"], result["gates"]), (DOCS_TEST, "-p taji-docs", DOCS_SHARD, False))
        self.assertIn("rdeps(taji)", run("engine/crates/taji/scripts/secret_scan.sh")["filter"])

    def test_no_rust_code_names_a_script_tested_elsewhere(self):
        root = changes.ROOT
        names = {"scripts/notices/" if p.endswith("*") else os.path.basename(p) for p in changes.SCRIPTS_TESTED_ELSEWHERE}
        for top in ("engine", "plugins", "substrate"):
            for path in glob.glob(os.path.join(root, top, "**", "*.rs"), recursive=True):
                with open(path, encoding="utf-8") as f:
                    text = f.read()
                for name in names:
                    with self.subTest(path=path, name=name):
                        self.assertNotIn(name, text)

    def test_python_sh_runs_everything(self):
        self.assertEqual(run("engine/crates/taji/scripts/python.sh"), EVERYTHING)

    def test_stage_package_and_the_bundler_run_every_typescript_test(self):
        for path in ("stage.sh", "package.sh", "bundle.ts", "bundle.test.ts"):
            path = "engine/crates/taji/scripts/" + path
            with self.subTest(path=path):
                result = run(path)
                self.assertTrue(result["ts"])
        self.assertFalse(run("engine/crates/taji/scripts/live_clock.py")["ts"])

    def test_every_file_a_typescript_test_names_runs_it(self):
        # The docs site's own tests are the docs job's.
        os.chdir(changes.ROOT)
        read = {}
        for test in glob.glob("*/**/*.test.ts*", recursive=True):
            if "node_modules" in test or test.startswith("docs-site/"):
                continue
            with open(test, encoding="utf-8") as source:
                text = source.read()
            for path in re.findall(r"""["'`:](?:\.{1,2}/)*((?:engine|substrate|docs|schema|packages|agent|window|ui|plugins)/[\w./-]+)["'`]""", text):
                if os.path.isfile(path):
                    read.setdefault(path, test)
            for path in re.findall(r"""new URL\(["'](\.{1,2}/[\w./-]+)["'], import\.meta\.url|import\.meta\.dir, ["']([\w./-]+)["']""", text):
                path = os.path.normpath(os.path.join(os.path.dirname(test), "".join(path)))
                if os.path.isfile(path):
                    read.setdefault(path, test)
        self.assertGreater(len(read), 30)
        self.assertEqual([f"{path}, read by {test}" for path, test in sorted(read.items()) if not run(path)["ts"]], [])

    def test_a_file_a_crate_includes_from_outside_runs_it(self):
        for path, name in (("ui/mock/app/site/zones.rs", "taji-script"), ("ui/public/offline.html", "taji-tailscale"), ("plugins/taji-gex/SKILL.md", "taji"), ("window/taji.nsi", "taji")):
            with self.subTest(path=path):
                result = run(path)
                self.assertIn(f"rdeps({name})", result["filter"])
                self.assertIn(f"-p {name} ", result["scope"] + " ")

    def test_a_tool_a_release_left_runs_every_typescript_test_and_a_python_one_the_gates(self):
        made = "engine/crates/taji/tests/fixtures/made/"
        for path, gates in (("next/pane/ui/plugin.tsx", False), ("0.6.0/pane/.pane/plugin.js", False), ("next/python/main.py", True)):
            with self.subTest(path=path):
                result = run(made + path)
                self.assertEqual((result["rust"], result["ts"], result["ts_full"], result["gates"]), (True, True, True, gates))

    def test_the_skill_and_the_sdk_sources_its_test_reads_run_every_typescript_test(self):
        for path in (
            "agent/skills/taji/SKILL.md", "agent/skills/taji/references/written.md", "packages/taji-py/src/taji/__init__.py",
            "packages/taji-py/src/taji/net.py", "packages/taji-ts/index.ts", "substrate/taji-sdk/src/table.rs",
        ):
            with self.subTest(path=path):
                result = run(path)
                self.assertTrue(result["ts"])
        self.assertFalse(run("packages/taji-py/src/taji/worker.py")["ts"])

    def test_the_gates_run_for_what_they_execute_and_for_nothing_else(self):
        for path in (
            "engine/crates/taji/scripts/boot.sh", "engine/crates/taji/scripts/desk_gate.sh", "engine/crates/taji/scripts/register_gate.sh",
            "engine/crates/taji/scripts/sidecar_gate.sh", "docs/plugins/examples/sidecars/sidecars/taji-plugin.toml", "engine/crates/taji/scripts/read_gate.py", "plugins/yahoo/scripts/python_gate.sh", "plugins/pyecho/pyecho.py",
            "engine/crates/taji/src/plugin_dev/replay.py", "agent/src/register.ts", "agent/src/mcp/stdio.ts", "agent/skills/taji/SKILL.md",
        ):
            with self.subTest(path=path):
                self.assertTrue(run(path)["gates"])
        for path in ("engine/crates/taji/scripts/tag.sh", "engine/crates/taji/scripts/notices.py", "engine/crates/taji/scripts/secret_scan.sh", "agent/src/mcp/stdio.test.ts", "docs/guide/app.md"):
            with self.subTest(path=path):
                self.assertFalse(run(path)["gates"])

    def test_every_job_running_the_heavy_stage_builds_the_plugins_its_tests_lay_built_first(self):
        # A cold plugin build inside the test outruns its timeout on a loaded runner.
        root = changes.ROOT
        laid = set()
        for path in glob.glob(os.path.join(root, "engine/crates/taji-open/tests/**/*.rs"), recursive=True):
            with open(path, encoding="utf-8") as f:
                laid.update(re.findall(r'lay_built\("([\w-]+)"', f.read()))
        self.assertTrue(laid)
        with open(os.path.join(root, "Makefile"), encoding="utf-8") as f:
            target = f.read().split("\nbuild-plugin-workspaces:", 1)[1].split("\n\n", 1)[0]
        for workflow in glob.glob(os.path.join(root, ".github/workflows/*.yml")):
            with open(workflow, encoding="utf-8") as f:
                lines = f.read().splitlines()
            anchors, name = {}, None
            for line in lines:
                anchor = re.match(r"(\s*)- &([\w-]+)$", line)
                if anchor:
                    name, indent = anchor[2], len(anchor[1])
                    anchors[name] = []
                elif name and len(line) - len(line.lstrip()) > indent:
                    anchors[name].append(line)
                else:
                    name = None
            jobs, job = {}, None
            for line in lines:
                header = re.match(r"  ([\w-]+):$", line)
                if header:
                    job = jobs.setdefault(header[1], [])
                elif job is not None:
                    alias = re.match(r"\s*- \*([\w-]+)$", line)
                    job.extend(anchors.get(alias[1], []) if alias else [line])
            for job, body in jobs.items():
                if not any("--profile heavy" in line for line in body):
                    continue
                built = {plugin for line in body if "make build-plugin-workspaces" in line for plugin in laid if f"plugins/{plugin}" in target}
                with self.subTest(workflow=os.path.basename(workflow), job=job):
                    self.assertEqual(built, laid)

    def test_code_is_rust_source_manifests_and_lockfiles_and_sidecar_is_its_directory(self):
        for path in ("engine/crates/taji/src/lib.rs", "plugins/discord/Cargo.toml", "plugins/taji-gex/Cargo.lock"):
            with self.subTest(path=path):
                self.assertTrue(run(path)["code"])
        for path in ("docs/guide/app.md", "window/src/main.ts", "engine/crates/taji/scripts/tag.sh"):
            with self.subTest(path=path):
                self.assertFalse(run(path)["code"])
        self.assertTrue(run("plugins/tailscale/sidecar/main.go")["sidecar"])
        self.assertFalse(run("plugins/tailscale/src/lib.rs")["sidecar"])
        self.assertTrue(run("Cargo.lock")["code"] and run("Cargo.lock")["sidecar"])


if __name__ == "__main__":
    unittest.main()
