//! Adversarial & edge-case tests designed to catch false positives,
//! pass-ordering bugs, and tricky CPython grammar interactions.

use alloy_pyfix::fix_source;

#[test]
fn preserves_curly_quotes_inside_valid_ascii_string_and_comments() {
    let src = "# comment with \u{201C}quotes\u{201D}\nmsg = \"He said \u{201C}hi\u{201D}\"\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn does_not_corrupt_assignment_after_colon_on_one_line_if() {
    let src = "if x == 1: y = 2\nif a = 1: b = 3";
    let res = fix_source(src);
    assert_eq!(res.source, "if x == 1: y = 2\nif a == 1: b = 3");
}

#[test]
fn does_not_corrupt_print_as_value_in_expressions() {
    let src = "ok = print is not None\nprint in globals()";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_c_comments_without_touching_floor_division() {
    let src = "// header comment\n    // indented comment\nx = 10 // 3\n";
    let res = fix_source(src);
    assert_eq!(res.source, "# header comment\n    # indented comment\nx = 10 // 3\n");
}

#[test]
fn fixes_c_style_brace_blocks_and_else_brace() {
    let src = "\
if x > 0 {
    print(x)
} else {
    print(0)
}";
    let res = fix_source(src);
    assert_eq!(res.source, "if x > 0:\n    print(x)\nelse:\n    print(0)");
}

#[test]
fn fixes_strict_equality_bang_in_double_colon_and_py2_raise() {
    let src = "\
if a === 1 && b !== 2 && c !in items::
    raise ValueError, \"bad value\"
import os,";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
if a == 1 and b != 2 and c not in items:
    raise ValueError(\"bad value\")
import os"
    );
}

#[test]
fn closes_unclosed_paren_inside_indented_function_before_return() {
    let src = "def f():\n    print(\"hi\"\n    return 1";
    let res = fix_source(src);
    assert_eq!(res.source, "def f():\n    print(\"hi\")\n    return 1");
}

#[test]
fn fixes_multiline_missing_commas_but_preserves_implicit_string_concat() {
    let src = "\
nums = [
    1
    2
    3
]
msg = (
    \"hello \"
    \"world\"
)";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
nums = [
    1,
    2,
    3
]
msg = (
    \"hello \"
    \"world\"
)"
    );
}

#[test]
fn fixes_multiline_unindented_function_with_return() {
    let src = "def add(a, b)\nx = a + b\nreturn x";
    let res = fix_source(src);
    assert_eq!(res.source, "def add(a, b):\n    x = a + b\n    return x");
}

#[test]
fn preserves_modern_python_syntax_untouched() {
    let src = "\
@staticmethod
def compute(xs: list[int], k: int = 2) -> dict[str, int]:
    if (n := len(xs)) > 0:
        vals = [x // k for x in xs if x != 0]
        res = \"yes\" if vals else \"no\"
        return {\"n\": n, \"ok\": 1 if res == \"yes\" else 0}
    return {}
";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_are_idempotent_on_second_pass() {
    let broken = "\
// test script
import path from os
function run(x) {
    let y = 007
    if x === y && !false
    pirnt \u{201C}ok
    y++
    retrun y
}";
    let pass1 = fix_source(broken);
    assert!(pass1.changed());
    let pass2 = fix_source(&pass1.source);
    assert_eq!(pass2.source, pass1.source);
    assert!(!pass2.changed());
}

#[test]
fn closes_unclosed_list_before_sibling_print_call() {
    let src = "numbers = [1, 2, 3, 4\nprint(numbers)";
    let res = fix_source(src);
    assert_eq!(res.source, "numbers = [1, 2, 3, 4]\nprint(numbers)");
}

#[test]
fn closes_unclosed_method_call_before_sibling_method_call() {
    let src = "\
class Calculator
    def __init__(self):
        self.history = []

    def add(self, a, b)
        result = a + b
        self.history.append(result)
        return result

    def show_history(self)
        for item in self.history
            print(item)

calc = Calculator()
calc.add(10, 20
calc.show_history()";
    let res = fix_source(src);
    assert!(res.source.contains("class Calculator:"));
    assert!(res.source.contains("def add(self, a, b):"));
    assert!(res.source.contains("def show_history(self):"));
    assert!(res.source.contains("for item in self.history:"));
    assert!(res.source.ends_with("calc = Calculator()\ncalc.add(10, 20)\ncalc.show_history()"));
}

#[test]
fn closes_unclosed_bracket_before_sibling_assignment_inside_function() {
    let src = "def f():\n    nums = [1, 2, 3\n    total = sum(nums)\n    return total";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "def f():\n    nums = [1, 2, 3]\n    total = sum(nums)\n    return total"
    );
}

#[test]
fn preserves_valid_multiline_calls_and_lists_with_closing_brackets() {
    let src = "\
items = [
    foo(1),
    bar(2),
]
unindented = [
foo(1),
bar(2)
]
chained = (
    calc.add(1, 2)
    + calc.add(3, 4)
)
";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}
