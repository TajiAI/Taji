import importlib.util
import os
import unittest

spec = importlib.util.spec_from_file_location("changes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "changes.py"))
changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changes)
members, dependents, suites = changes.members, changes.dependents, changes.suites

PACKAGES = members()
GRAPH = dependents()
EVERYTHING = {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": True, "ts": True, "ts_full": True, "docs": True, "gates": True}


def run(*paths):
    return suites(list(paths), PACKAGES, GRAPH)


class Suites(unittest.TestCase):
    def test_the_workspace_members_are_read_with_their_package_names(self):
        self.assertEqual(PACKAGES["engine/crates/taji/"], "taji")
        self.assertEqual(PACKAGES["plugins/whatsapp/"], "taji-whatsapp")

    def test_a_plugin_change_tests_that_plugin_and_what_depends_on_it(self):
        self.assertEqual(
            run("plugins/whatsapp/src/lib.rs"),
            {"rust": True, "filter": "rdeps(taji-whatsapp)", "scope": "-p taji -p taji-open -p taji-whatsapp", "shards": "[1]", "substrate": False, "ts": False, "ts_full": False, "docs": False, "gates": False},
        )

    def test_the_packages_are_every_transitive_dependent(self):
        self.assertEqual(GRAPH["taji-whatsapp"], {"taji", "taji-open"})
        scope = run("engine/crates/taji-trading/src/lib.rs")["scope"].split()
        self.assertIn("taji-trading", scope)
        self.assertIn("taji-open", scope)
        self.assertNotIn("taji-whatsapp", scope)

    def test_a_docs_page_runs_the_docs_test_alone(self):
        self.assertEqual(run("docs/guide/app.md"), {"rust": True, "filter": "binary_id(taji::docs)", "scope": "-p taji", "shards": "[1]", "substrate": False, "ts": False, "ts_full": False, "docs": True, "gates": False})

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
        self.assertEqual(run("plugins/whatsapp/README.md")["filter"], "binary_id(taji::docs) | rdeps(taji-whatsapp)")

    def test_the_window_runs_typescript_alone(self):
        self.assertEqual(run("window/src/main.ts"), {"rust": False, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": True, "ts_full": False, "docs": False, "gates": False})

    def test_the_page_runs_both_in_full_as_the_kernel_embeds_it(self):
        self.assertEqual(run("ui/src/app.tsx"), {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": True, "ts_full": False, "docs": False, "gates": True})

    def test_the_lockfile_toolchain_and_workflows_run_everything(self):
        for path in ("Cargo.lock", "rust-toolchain.toml", ".github/workflows/ci.yml", ".config/nextest.toml"):
            with self.subTest(path=path):
                self.assertEqual(run("docs/guide/app.md", path), EVERYTHING)

    def test_substrate_runs_its_workspace_and_the_root_in_full(self):
        self.assertEqual(run("substrate/taji-types/src/lib.rs"), {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": True, "ts": False, "ts_full": False, "docs": False, "gates": True})

    def test_the_docs_site_runs_neither(self):
        self.assertEqual(run("docs-site/src/css/custom.css"), {"rust": False, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": False, "ts_full": False, "docs": True, "gates": False})

    def test_a_plugins_manifest_runs_the_docs_site_and_its_rust_code_does_not(self):
        self.assertTrue(run("plugins/whatsapp/taji.json")["docs"])
        self.assertFalse(run("plugins/whatsapp/src/lib.rs")["docs"])

    def test_an_unknown_path_runs_both_in_full(self):
        self.assertEqual(run("somewhere/new.txt"), {"rust": True, "filter": "", "scope": "--workspace", "shards": "[1, 2, 3, 4]", "substrate": False, "ts": True, "ts_full": True, "docs": True, "gates": True})


if __name__ == "__main__":
    unittest.main()
