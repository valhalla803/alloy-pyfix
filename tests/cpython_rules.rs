//! Integration test suite mirroring CPython `Grammar/python.gram`, `pegen_errors.c`,
//! and `tokenizer.c` syntax error cases.

use alloy_pyfix::fix_source;

#[test]
fn valid_python_is_unchanged() {
    let src = "\
def greet(name: str) -> str:
    items = [x * 2 for x in range(5) if x % 2 == 0]
    msg = \"hello && world: if x = 1\"
    if name == \"alloy\" and len(items) > 0:
        return f\"{msg} {name}\"
    return \"ok\"
";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_missing_colons_and_assign_in_if() {
    let src = "if x = 5\n    print(x)\nelse if x = 3\n    print(3)\nelse\n    print(0)";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "if x == 5:\n    print(x)\nelif x == 3:\n    print(3)\nelse:\n    print(0)"
    );
    assert!(res.applied_count() >= 5);
}

#[test]
fn fixes_def_missing_parens_and_colon() {
    let res = fix_source("def hello\n    return 1");
    assert_eq!(res.source, "def hello():\n    return 1");
}

#[test]
fn fixes_unterminated_string_and_unclosed_paren() {
    let res = fix_source("print(\"hello world");
    assert_eq!(res.source, "print(\"hello world\")");
}

#[test]
fn fixes_mismatched_brackets() {
    let res = fix_source("nums = [1, 2, 3)");
    assert_eq!(res.source, "nums = [1, 2, 3]");
}

#[test]
fn fixes_reversed_import_and_print_parens() {
    let src = "import path from os\nprint path";
    let res = fix_source(src);
    assert_eq!(res.source, "from os import path\nprint(path)");
}

#[test]
fn fixes_c_logical_ops_and_diamond_op() {
    let src = "if a && b || c <> 0:\n    pass";
    let res = fix_source(src);
    assert_eq!(res.source, "if a and b or c != 0:\n    pass");
}

#[test]
fn fixes_missing_commas_in_list_and_dict() {
    let src = "a = [1 2 3]\nb = {\"x\": 1 \"y\": 2}";
    let res = fix_source(src);
    assert_eq!(res.source, "a = [1, 2, 3]\nb = {\"x\": 1, \"y\": 2}");
}

#[test]
fn fixes_except_tuple_and_indentation() {
    let src = "try\nx = 1 / 0\nexcept ValueError, ZeroDivisionError\nprint(\"err\")";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "try:\n    x = 1 / 0\nexcept (ValueError, ZeroDivisionError):\n    print(\"err\")"
    );
}

#[test]
fn fixes_empty_block_before_else_and_tabs() {
    let src = "if ok:\nelse:\n\tprint(1)";
    let res = fix_source(src);
    assert_eq!(res.source, "if ok:\n    pass\nelse:\n    print(1)");
}

#[test]
fn fixes_split_operators_and_unexpected_first_indent() {
    let src = "    if a = = 1 and b ! = 2:\n        print(a)";
    let res = fix_source(src);
    assert_eq!(res.source, "if a == 1 and b != 2:\n        print(a)");
}

#[test]
fn ignores_errors_inside_strings_and_comments() {
    let src = "# if x = 1 && y\ns = 'def foo else if [1 2)'\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_curly_quotes_and_leading_zeros() {
    let src = "msg = \u{201C}hello\u{201D}\ncode = 007\npi = 0.5\nhexv = 0x10";
    let res = fix_source(src);
    assert_eq!(res.source, "msg = \"hello\"\ncode = 7\npi = 0.5\nhexv = 0x10");
}

#[test]
fn fixes_js_function_let_const_and_inc_dec() {
    let src = "function bump(n)\n    let x = 0\n    x++\n    retrun x";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "def bump(n):\n    x = 0\n    x += 1\n    return x"
    );
}

#[test]
fn fixes_bang_not_and_bool_null_literals() {
    let src = "flag = false\nval = null\nif !flag && val == null:\n    flag = true";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "flag = False\nval = None\nif not flag and val == None:\n    flag = True"
    );
}

#[test]
fn preserves_user_defined_variable_named_true() {
    let src = "true = 42\nprint(true)";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_catch_and_except_missing_as() {
    let src = "try:\n    run()\ncatch ValueError e\n    print(e)";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "try:\n    run()\nexcept ValueError as e:\n    print(e)"
    );
}

#[test]
fn fixes_class_extends_and_for_header() {
    let src = "class Dog extends Animal\n    pass\nfor (i in range(3))\n    print(i)\nfor x = range(2)\n    print(x)";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "class Dog(Animal):\n    pass\nfor i in range(3):\n    print(i)\nfor x in range(2):\n    print(x)"
    );
}

#[test]
fn fixes_with_missing_as_and_dict_equals() {
    let src = "cfg = {\"host\" = \"localhost\", \"port\" = 8080}\nwith open(\"a.txt\") f\n    data = f.read()";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "cfg = {\"host\": \"localhost\", \"port\": 8080}\nwith open(\"a.txt\") as f:\n    data = f.read()"
    );
}

#[test]
fn fixes_unindent_mismatch_using_indstack() {
    let src = "def f():\n    if True:\n        x = 1\n      y = 2\n    return y";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "def f():\n    if True:\n        x = 1\n    y = 2\n    return y"
    );
}

#[test]
fn fixes_keyword_typos_chained_with_print_and_string() {
    let src = "improt os\npirnt \"done";
    let res = fix_source(src);
    assert_eq!(res.source, "import os\nprint(\"done\")");
}

#[test]
fn emits_suggested_diagnostics_for_ambiguous_grammar() {
    let src = "def bad(a=1, b):\n    return f\"val: {}\"";
    let res = fix_source(src);
    let suggestions = res.suggestions();
    assert_eq!(suggestions.len(), 2);
    assert_eq!(suggestions[0].rule, "PYFIX_DEFAULT_PARAM_ORDER");
    assert_eq!(suggestions[1].rule, "PYFIX_EMPTY_FSTRING_EXPR");
}

#[test]
fn fixes_multi_error_real_world_mobile_script() {
    let src = "\
import sys from os
function check(n)
    let ok = false
    if n = 007 && !ok
    pirnt \u{201C}matched
";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
from os import sys
def check(n):
    ok = False
    if n == 7 and not ok:
        print(\"matched\")
"
    );
}
