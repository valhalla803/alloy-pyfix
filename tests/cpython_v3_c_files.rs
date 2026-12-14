use alloy_pyfix::{Confidence, fix_source};

#[test]
fn fixes_future_dunder_and_typos_and_diagnoses_unknown_feature() {
    let src = "from future import annotation\nfrom __future__ import print_functions\nfrom __future__ import braces\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "from __future__ import annotations\nfrom __future__ import print_function\nfrom __future__ import braces\n"
    );
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_FUTURE_DUNDER"));
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_FUTURE_TYPO"));
    assert!(res
        .suggestions()
        .iter()
        .any(|r| r.rule == "PYFIX_UNDEFINED_FUTURE_FEATURE"));
}

#[test]
fn fixes_py2_ur_ru_string_prefixes_to_raw() {
    let src = "a = ur\"hello\\nworld\"\nb = RU'raw'\n";
    let res = fix_source(src);
    assert_eq!(res.source, "a = r\"hello\\nworld\"\nb = r'raw'\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_PY2_UR_PREFIX"));
}

#[test]
fn diagnoses_invalid_escapes_and_truncated_hex_without_touching_raw_strings() {
    let src = "a = \"\\d+\"\nb = \"\\x1\"\nc = \"\\u12\"\nd = r\"\\d+\\s+\"\ne = \"ok\\n\\t\\x41\\u0041\"\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INVALID_ESCAPE_SEQ" && r.line == 1));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INVALID_HEX_ESCAPE" && r.line == 2));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INVALID_HEX_ESCAPE" && r.line == 3));
    assert!(!suggs.iter().any(|r| r.line == 4 || r.line == 5));
}

#[test]
fn diagnoses_symtable_scope_conflicts_in_functions() {
    let src = "\
def f(x):
    global x
def g():
    y = 1
    global y
def h():
    z: int = 1
    global z
def k():
    global w
    nonlocal w
def m():
    from os import *
";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_PARAM_AND_GLOBAL"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_ASSIGN_BEFORE_GLOBAL"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_ANNOT_AND_GLOBAL"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_GLOBAL_AND_NONLOCAL"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_IMPORT_STAR_NOT_MODULE"));
}

#[test]
fn allows_valid_global_and_nonlocal_before_assignment() {
    let src = "\
def outer():
    count = 0
    def inner():
        global g_val
        nonlocal count
        g_val = 1
        count += 1
";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
    assert!(res.suggestions().is_empty());
}

#[test]
fn fixes_for_if_typo_to_for_in() {
    let src = "for x if range(5):\n    print(x)\n";
    let res = fix_source(src);
    assert_eq!(res.source, "for x in range(5):\n    print(x)\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_FOR_IF_TO_IN"));
}

#[test]
fn diagnoses_invalid_del_yield_assign_augassign_and_walrus() {
    let src = "\
del a = 1
def gen():
    yield x = 1
x, y += 1
[a] += 1
(a.b := 1)
(arr[0] := 2)
xs = [v := 1 for v in range(3)]
";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INVALID_DEL_TARGET"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_ASSIGN_TO_YIELD"));
    assert_eq!(
        suggs
            .iter()
            .filter(|r| r.rule == "PYFIX_ILLEGAL_AUGASSIGN_TARGET")
            .count(),
        2
    );
    assert_eq!(
        suggs
            .iter()
            .filter(|r| r.rule == "PYFIX_INVALID_WALRUS_TARGET")
            .count(),
        2
    );
    assert!(suggs
        .iter()
        .any(|r| r.rule == "PYFIX_WALRUS_REBINDS_COMP_VAR" && r.confidence == Confidence::Suggested));
}

#[test]
fn preserves_valid_parenthesized_augassign_and_valid_walrus_in_comp() {
    let src = "(a) += 1\nvals = [y for x in range(5) if (y := x * 2) > 4]\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
    assert!(res.suggestions().is_empty());
}
