"""python3 -m unittest discover -s scripts/quality"""
import json, unittest
import quality as q

BODY = "".join(f"    let value_{i} = first.call_{i}(second, {i}) + other;\n" for i in range(12))


def tree(**files):
    return {f"crates/{k.replace('__', '/src/')}.rs": v for k, v in files.items()}


class Quality(unittest.TestCase):
    def check(self, old, new, clippy=None):
        return q.compare(q.measure(old), q.measure(new), clippy)

    def test_counts_code_only(self):
        src = '// note\n/* two\nlines */\nfn a() { let s = "// not { a comment"; }\n\n#[cfg(test)]\nmod tests {\n    fn b() { todo!() }\n}\nfn c<\'a>(x: &\'a str) {}\n'
        m = q.measure(tree(a__lib=src))
        self.assertEqual(m["lines"], {"crates/a/src/lib.rs": 2})
        self.assertEqual([k.split()[1] for k in m["funcs"]], ["a", "c"])
        self.assertFalse(m["macros"])

    def test_test_only_files_are_left_out(self):
        m = q.measure(tree(a__lib="mod x;\n", a__x="fn f() {}\n#[cfg(test)]\nmod tests;\n", **{"a__x/tests": "fn t() { dbg!(1); }\n"}))
        self.assertEqual(sorted(m["lines"]), ["crates/a/src/lib.rs", "crates/a/src/x.rs"])

    def test_copied_code_is_named(self):
        old = tree(a__lib=f"fn a() {{\n{BODY}}}\n")
        new = {**old, **tree(b__lib=f"fn b() {{\n{BODY}}}\n")}
        bad, warn = self.check(old, new)
        self.assertEqual(bad, [])
        self.assertEqual(len(warn), 1)
        self.assertIn("crates/b/src/lib.rs:1-", warn[0])
        self.assertIn("crates/a/src/lib.rs", warn[0])
        self.assertEqual(self.check(new, new), ([], []))

    def test_growth(self):
        fn = lambda n: "fn long() {\n" + "    go();\n" * n + "}\n"
        self.assertEqual(self.check(tree(a__lib=fn(100)), tree(a__lib=fn(110)))[1], [])
        self.assertIn("`long`", self.check(tree(a__lib=fn(100)), tree(a__lib=fn(130)))[1][0])
        self.assertEqual(self.check(tree(a__lib=fn(130)), tree(a__lib=fn(135)))[1], [], "small growth of an old one is let through")

    def test_globals_threads_and_leftovers(self):
        new = "static STATE: std::sync::Mutex<u8> = x();\nstatic NAME: &str = \"\";\nfn f() { std::thread::spawn(g); dbg!(1); }\n"
        bad, warn = self.check(tree(a__lib=""), tree(a__lib=new))
        self.assertEqual(len(bad), 1)
        self.assertTrue(any("STATE" in w for w in warn) and any("thread" in w for w in warn) and len(warn) == 2, warn)

    def test_a_lock_that_crashes_after_another_crash_fails(self):
        src = "fn f() {\n    A.lock().unwrap().push(1);\n    B\n        .write()\n        .expect(\"b\");\n    C.lock().unwrap_or_else(|e| e.into_inner());\n    D.read(&mut x).unwrap();\n}\n#[test]\nfn t() { A.lock().unwrap(); }\n"
        bad, warn = self.check(tree(a__lib=src), tree(a__lib=src))
        self.assertEqual(warn, [])
        self.assertEqual(len(bad), 2, bad)
        self.assertIn("a/src/lib.rs:2`", bad[0])
        self.assertIn("a/src/lib.rs:4`", bad[1])

    def test_new_crate_dependency_fails(self):
        bad, _ = self.check({}, {"crates/coppercraft-geom/Cargo.toml": "[dependencies]\ncoppercraft-engine = { path = \"x\" }\n[dev-dependencies]\ncoppercraft-model.workspace = true\n"})
        self.assertEqual(len(bad), 1)
        self.assertIn("coppercraft-geom -> coppercraft-engine", bad[0])

    def test_clippy_counts_and_limit(self):
        msg = lambda line: json.dumps(dict(reason="compiler-message", message=dict(level="warning", code=dict(code="clippy::made_up"), spans=[dict(is_primary=True, file_name="a.rs", byte_start=line, line_start=line)])))
        done = json.dumps(dict(reason="build-finished", success=True))
        c = q.clippy_counts([msg(1), msg(1), msg(2), done])
        self.assertEqual(c["counts"], {"clippy::made_up": 2})
        self.assertEqual(len(self.check({}, {}, c)[0]), 1)
        with self.assertRaises(SystemExit):
            q.clippy_counts([msg(1), json.dumps(dict(reason="build-finished", success=False))])


if __name__ == "__main__":
    unittest.main()
