//! Tests for deep CPython `Grammar/python.gram` & `compile.c` inversions in `pass_cpython_extra`.

use alloy_pyfix::fix_source;

#[test]
fn fixes_unparenthesized_comprehension_tuple() {
    let src = "pairs = [x, y for x, y in zip(a, b)]";
    let res = fix_source(src);
    assert_eq!(res.source, "pairs = [(x, y) for x, y in zip(a, b)]");
}

#[test]
fn does_not_touch_valid_dict_comprehension() {
    let src = "d = {k: v for k, v in items}";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_missing_dict_value_after_colon() {
    let src = "d = {\"a\":, \"b\": 2}";
    let res = fix_source(src);
    assert_eq!(res.source, "d = {\"a\": None, \"b\": 2}");
}

#[test]
fn fixes_switch_default_to_match_case() {
    let src = "\
switch cmd
    case \"start\":
        run()
    default
        stop()";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
match cmd:
    case \"start\":
        run()
    case _:
        stop()"
    );
}

#[test]
fn fixes_lambda_tuple_params_and_arrow() {
    let src = "f = lambda (x, y): x + y\ng = lambda n => n * 2";
    let res = fix_source(src);
    assert_eq!(res.source, "f = lambda x, y: x + y\ng = lambda n: n * 2");
}

#[test]
fn fixes_py2_exec_and_bare_walrus() {
    let src = "exec \"x = 1\"\ny := 42";
    let res = fix_source(src);
    assert_eq!(res.source, "exec(\"x = 1\")\ny = 42");
}

#[test]
fn fixes_missing_commas_in_import_global_nonlocal_del() {
    let src = "\
import os sys math
from os import path sep
global a b c
nonlocal x y
del p q";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
import os, sys, math
from os import path, sep
global a, b, c
nonlocal x, y
del p, q"
    );
}

#[test]
fn preserves_import_with_as_alias() {
    let src = "import numpy as np\nfrom os import path as p";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn diagnoses_try_without_except_and_top_level_return() {
    let src = "try:\n    x = 1\nreturn x";
    let res = fix_source(src);
    let rules: Vec<&str> = res.suggestions().iter().map(|r| r.rule).collect();
    assert!(rules.contains(&"PYFIX_TRY_NO_HANDLER"));
    assert!(rules.contains(&"PYFIX_TOP_LEVEL_JUMP"));
}
