use alloy_pyfix::{Confidence, fix_source};

#[test]
fn fixes_unicode_punctuation_and_invisible_chars_outside_strings() {
    let src = "\u{FEFF}x\u{200B} \u{FF1D} [1\u{060C} 2\u{FF0C} 3]\u{061B}\ny\u{00A0}= \"keep \u{060C} inside\"\n";
    let res = fix_source(src);
    assert_eq!(res.source, "x = [1, 2, 3];\ny = \"keep \u{060C} inside\"\n");
    assert!(res.converged);
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_UNICODE_PUNCT"));
}

#[test]
fn fixes_trailing_spaces_after_line_continuation_backslash() {
    let src = "x = 1 + \\   \n    2\n";
    let res = fix_source(src);
    assert_eq!(res.source, "x = 1 + \\\n    2\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_TRAILING_BACKSLASH_SPACE"));
}

#[test]
fn preserves_backslash_spaces_inside_triple_quoted_strings() {
    let src = "s = \"\"\"hello \\   \nworld\"\"\"\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn fixes_py2_backticks_to_repr() {
    let src = "s = `x + 1`\n# keep `comment`\nt = \"`str`\"\n";
    let res = fix_source(src);
    assert_eq!(res.source, "s = repr(x + 1)\n# keep `comment`\nt = \"`str`\"\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_PY2_BACKTICK"));
}

#[test]
fn diagnoses_invalid_radix_digits_and_incomplete_exponents() {
    let src = "a = 0b102\nb = 0o89\nc = 0x1G\nd = 1e+\n";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert_eq!(suggs.iter().filter(|r| r.rule == "PYFIX_INVALID_RADIX_DIGIT").count(), 3);
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INCOMPLETE_EXPONENT"));
}

#[test]
fn fixes_reversed_comparisons_and_not_is_not_eq() {
    let src = "if a =< b and c => d:\n    if x not is None and y not == 0:\n        pass\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "if a <= b and c >= d:\n    if x is not None and y != 0:\n        pass\n"
    );
    assert!(res.converged);
}

#[test]
fn fixes_dict_double_colon_without_touching_set_slices() {
    let src = "d = {\"a\":: 1}\ns = {arr[::2]}\n";
    let res = fix_source(src);
    assert_eq!(res.source, "d = {\"a\": 1}\ns = {arr[::2]}\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_DICT_DOUBLE_COLON"));
}

#[test]
fn fixes_assert_tuple_without_corrupting_tuple_comparison() {
    let src = "assert (x > 0, \"must be positive\")\nassert (a, b) == (1, 2)\n";
    let res = fix_source(src);
    assert_eq!(res.source, "assert x > 0, \"must be positive\"\nassert (a, b) == (1, 2)\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_ASSERT_TUPLE"));
}

#[test]
fn fixes_with_and_between_context_managers() {
    let src = "with open('a') as f and open('b') as g:\n    pass\n";
    let res = fix_source(src);
    assert_eq!(res.source, "with open('a') as f, open('b') as g:\n    pass\n");
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_WITH_AND"));
}

#[test]
fn diagnoses_pegen_except_imports_and_def_params() {
    let src = "\
try:
    work()
except:
    pass
except ValueError:
    pass
import .localmod
from pkg import sub.mod
def f(a, *,):
    pass
def g(a=1, b):
    pass
";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_BARE_EXCEPT_NOT_LAST"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_INVALID_RELATIVE_IMPORT"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_DOTTED_FROM_IMPORT"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_BARE_STAR_PARAM"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_DEFAULT_PARAM_ORDER"));
}

#[test]
fn fixes_bare_starred_target_and_scope_decl_assign() {
    let src = "*rest = [1, 2, 3]\ndef outer():\n    step = 0\n    def inner():\n        global count = 0\n        nonlocal step = 1\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "*rest, = [1, 2, 3]\ndef outer():\n    step = 0\n    def inner():\n        global count\n        count = 0\n        nonlocal step\n        step = 1\n"
    );
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_BARE_STAR_TARGET"));
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_SCOPE_DECL_ASSIGN"));
}

#[test]
fn diagnoses_symtable_duplicate_param_module_nonlocal_and_late_future() {
    let src = "x = 1\nfrom __future__ import annotations\nnonlocal x\ndef dup(a, b, a):\n    return a\n";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_FUTURE_NOT_FIRST" && r.confidence == Confidence::Suggested));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_NONLOCAL_AT_MODULE"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_DUPLICATE_PARAM"));
}

#[test]
fn allows_multiline_docstring_before_future_import_and_kwonly_after_star() {
    let src = "\"\"\"\nModule docstring.\nLine 2.\n\"\"\"\nfrom __future__ import annotations\n\ndef ok(a=1, *, b):\n    return a + b\n";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
    assert!(res.suggestions().is_empty());
}
