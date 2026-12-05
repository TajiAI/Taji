import importlib.util
import os
import unittest

spec = importlib.util.spec_from_file_location("changes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "changes.py"))
changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changes)
members, dependents, suites = changes.members, changes.dependents, changes.suites

PACKAGES = members()
GRAPH = dependents()
EVERYTHING = {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": True, "ts": True, "ts_full": True, "docs": True, "gates": True, "workspaces": True}
DOCS_TEST = "binary_id(taji::docs)"
FIXTURE_TEST = "(binary_id(taji) & test(=wire::fixture::the_wire_fixture_is_the_kernels))"


def run(*paths):
    return suites(list(paths), PACKAGES, GRAPH)


class Suites(unittest.TestCase):
    def test_the_workspace_members_are_read_with_their_package_names(self):
        self.assertEqual(PACKAGES["engine/crates/taji/"], "taji")
        self.assertEqual(PACKAGES["plugins/whatsapp/"], "taji-whatsapp")

    def test_a_plugin_change_tests_that_plugin_and_what_depends_on_it(self):
        self.assertEqual(
            run("plugins/whatsapp/src/lib.rs"),
            {"rust": True, "filter": f"{DOCS_TEST} | rdeps(taji-whatsapp)", "scope": "-p taji -p taji-open -p taji-whatsapp", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": False, "ts_full": False, "docs": False, "gates": False, "workspaces": False},
        )

    def test_the_packages_are_every_transitive_dependent(self):
        self.assertEqual(GRAPH["taji-whatsapp"], {"taji", "taji-open"})
        scope = run("engine/crates/taji-trading/src/lib.rs")["scope"].split()
        self.assertIn("taji-trading", scope)
        self.assertIn("taji-open", scope)
        self.assertNotIn("taji-whatsapp", scope)

    def test_a_docs_page_runs_the_docs_test_alone(self):
        self.assertEqual(run("docs/guide/app.md"), {"rust": True, "filter": "binary_id(taji::docs)", "scope": "-p taji", "shards": "[1]", "substrate": False, "ts": False, "ts_full": False, "docs": True, "gates": False, "workspaces": False})

    def test_a_gate_script_or_a_plugins_python_runs_the_gates(self):
        for path in ("engine/crates/taji/scripts/python_gate.sh", "engine/crates/taji/scripts/contend.py", "plugins/edgar/python/edgar_worker.py"):
            with self.subTest(path=path):
                self.assertTrue(run(path)["gates"])
        self.assertFalse(run("engine/crates/taji/src/lib.rs")["gates"])

    def test_a_typescript_source_narrows_the_typescript_tests_and_anything_else_runs_them_all(self):
        self.assertFalse(run("window/src/main.ts", "packages/kit/button.tsx")["ts_full"])
        for path in ("window/src/style.css", "window/package.json", "pnpm-lock.yaml"):
            with self.subTest(path=path):
                self.assertTrue(run("window/src/main.ts", path)["ts_full"])

    def test_a_plugin_readme_runs_the_docs_test_and_the_plugins_own(self):
        self.assertEqual(run("plugins/whatsapp/README.md")["filter"], f"{DOCS_TEST} | rdeps(taji-whatsapp)")

    def test_the_window_runs_typescript_and_the_docs_test_which_scans_it_for_variables(self):
        self.assertEqual(run("window/src/main.ts"), {"rust": True, "filter": DOCS_TEST, "scope": "-p taji", "shards": "[1]", "substrate": False, "ts": True, "ts_full": False, "docs": False, "gates": False, "workspaces": False})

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
                self.assertEqual(result["scope"], "-p taji -p taji-open")
                self.assertTrue(result["ts"])
        self.assertIn("rdeps(taji-tailscale)", run("ui/public/offline.html")["filter"])

    def test_a_narrowed_run_reaching_taji_takes_four_shards_and_one_that_does_not_takes_one(self):
        self.assertEqual(run("engine/crates/taji-trading/src/lib.rs")["shards"], "[1, 2, 3, 4]")
        self.assertEqual(run("engine/crates/taji-open/src/main.rs")["shards"], "[1]")
        self.assertEqual(run("docs/guide/app.md")["shards"], "[1]")

    def test_a_separate_workspace_runs_its_job_and_not_the_root_suite(self):
        for path in ("plugins/taji-gex/src/lib.rs", "plugins/taji-darkpool/Cargo.lock", "plugins/taji-orderflow/src/lib.rs"):
            with self.subTest(path=path):
                result = run(path)
                self.assertTrue(result["workspaces"])
                self.assertEqual(result["filter"], DOCS_TEST)
        # taji-host builds taji-sdk as a path dependency, which no member's rdeps names: the root runs in full.
        result = run("packages/taji-rs/src/lib.rs")
        self.assertTrue(result["workspaces"])
        self.assertEqual(result["scope"], "--workspace")

    def test_the_lockfile_toolchain_and_workflows_run_everything(self):
        for path in ("Cargo.lock", "rust-toolchain.toml", ".github/workflows/ci.yml", ".config/nextest.toml"):
            with self.subTest(path=path):
                self.assertEqual(run("docs/guide/app.md", path), EVERYTHING)

    def test_substrate_runs_its_workspace_and_the_root_in_full(self):
        self.assertEqual(run("substrate/taji-types/src/lib.rs"), {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": True, "ts": False, "ts_full": False, "docs": False, "gates": True, "workspaces": False})

    def test_the_docs_site_runs_neither(self):
        self.assertEqual(run("docs-site/src/css/custom.css"), {"rust": False, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": False, "ts_full": False, "docs": True, "gates": False, "workspaces": False})

    def test_a_plugins_manifest_runs_the_docs_site_and_its_rust_code_does_not(self):
        self.assertTrue(run("plugins/whatsapp/taji.json")["docs"])
        self.assertFalse(run("plugins/whatsapp/src/lib.rs")["docs"])

    def test_an_unknown_path_runs_both_in_full(self):
        self.assertEqual(run("somewhere/new.txt"), {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": True, "ts_full": True, "docs": True, "gates": True, "workspaces": False})


if __name__ == "__main__":
    unittest.main()
