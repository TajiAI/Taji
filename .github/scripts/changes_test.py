import importlib.util
import os
import unittest

spec = importlib.util.spec_from_file_location("changes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "changes.py"))
changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changes)
members, suites = changes.members, changes.suites

PACKAGES = members()


def run(*paths):
    return suites(list(paths), PACKAGES)


class Suites(unittest.TestCase):
    def test_the_workspace_members_are_read_with_their_package_names(self):
        self.assertEqual(PACKAGES["engine/crates/taji/"], "taji")
        self.assertEqual(PACKAGES["plugins/whatsapp/"], "taji-whatsapp")

    def test_a_plugin_change_tests_that_plugin_and_what_depends_on_it(self):
        self.assertEqual(run("plugins/whatsapp/src/lib.rs"), {"rust": True, "filter": "rdeps(taji-whatsapp)", "substrate": False, "ts": False, "docs": False})

    def test_a_docs_page_runs_the_docs_test_alone(self):
        self.assertEqual(run("docs/guide/app.md"), {"rust": True, "filter": "binary_id(taji::docs)", "substrate": False, "ts": False, "docs": True})

    def test_a_plugin_readme_runs_the_docs_test_and_the_plugins_own(self):
        self.assertEqual(run("plugins/whatsapp/README.md")["filter"], "binary_id(taji::docs) | rdeps(taji-whatsapp)")

    def test_the_window_runs_typescript_alone(self):
        self.assertEqual(run("window/src/main.ts"), {"rust": False, "filter": "", "substrate": False, "ts": True, "docs": False})

    def test_the_page_runs_both_in_full_as_the_kernel_embeds_it(self):
        self.assertEqual(run("ui/src/app.tsx"), {"rust": True, "filter": "", "substrate": False, "ts": True, "docs": False})

    def test_the_lockfile_toolchain_and_workflows_run_everything(self):
        everything = {"rust": True, "filter": "", "substrate": True, "ts": True, "docs": True}
        for path in ("Cargo.lock", "rust-toolchain.toml", ".github/workflows/ci.yml", ".config/nextest.toml"):
            with self.subTest(path=path):
                self.assertEqual(run("docs/guide/app.md", path), everything)

    def test_substrate_runs_its_workspace_and_the_root_in_full(self):
        self.assertEqual(run("substrate/taji-types/src/lib.rs"), {"rust": True, "filter": "", "substrate": True, "ts": False, "docs": False})

    def test_the_docs_site_runs_neither(self):
        self.assertEqual(run("docs-site/src/css/custom.css"), {"rust": False, "filter": "", "substrate": False, "ts": False, "docs": True})

    def test_a_plugins_manifest_runs_the_docs_site_and_its_rust_code_does_not(self):
        self.assertTrue(run("plugins/whatsapp/taji.json")["docs"])
        self.assertFalse(run("plugins/whatsapp/src/lib.rs")["docs"])

    def test_an_unknown_path_runs_both_in_full(self):
        self.assertEqual(run("somewhere/new.txt"), {"rust": True, "filter": "", "substrate": False, "ts": True, "docs": True})


if __name__ == "__main__":
    unittest.main()
