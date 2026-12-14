use alloy_pyfix::{Confidence, fix_source};

#[test]
fn fixes_is_and_is_not_with_literals_without_touching_none_or_bools() {
    let src = "if x is 2 and y is not \"ok\" and z is None and w is True:\n    pass\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "if x == 2 and y != \"ok\" and z is None and w is True:\n    pass\n"
    );
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_IS_LITERAL"));
}

#[test]
fn diagnoses_codegen_control_flow_and_except_star_jumps() {
    let src = "\
del None
return 1
yield 2
break
for x in xs:
    try:
        work()
    except* ValueError:
        break
    finally:
        return 0
";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_CANNOT_DELETE_LITERAL"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_RETURN_OUTSIDE_FUNCTION"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_YIELD_OUTSIDE_FUNCTION"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_JUMP_OUTSIDE_LOOP"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_JUMP_IN_EXCEPT_STAR"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_RETURN_IN_FINALLY"));
}

#[test]
fn fixes_fstring_stray_rbrace_and_diagnoses_empty_braces_preserving_valid_fstrings() {
    let src = "a = f\"hello {}\"\nb = f\"close } here\"\nc = f\"ok {x!r} {{escaped}}\"\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "a = f\"hello {}\"\nb = f\"close }} here\"\nc = f\"ok {x!r} {{escaped}}\"\n"
    );
    assert!(res.suggestions().iter().any(|r| r.rule == "PYFIX_EMPTY_FSTRING_EXPR"));
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_FSTRING_STRAY_RBRACE"));
}

#[test]
fn diagnoses_invalid_fstring_conversion_and_empty_debug_eq() {
    let src = "a = f\"{x!z}\"\nb = f\"{=}\"\n";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_FSTRING_INVALID_CONVERSION"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_FSTRING_EMPTY_EXPR"));
}

#[test]
fn fixes_match_case_arrow_and_pep695_type_alias_eq() {
    let src = "type UserId == int\nmatch code:\n    case 200 =>\n        ok = True\n";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "type UserId = int\nmatch code:\n    case 200:\n        ok = True\n"
    );
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_TYPE_ALIAS_EQ"));
    assert!(res.records.iter().any(|r| r.rule == "PYFIX_CASE_ARROW"));
}

#[test]
fn diagnoses_wildcard_case_order_and_pep695_type_params() {
    let src = "\
match x:
    case _:
        pass
    case 1:
        pass
def f[]():
    pass
class Box[T, T]:
    pass
";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_WILDCARD_CASE_NOT_LAST"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_EMPTY_TYPE_PARAMS"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_DUPLICATE_TYPE_PARAM" && r.confidence == Confidence::Suggested));
}

#[test]
fn fixes_deep_grammar_inversions_except_star_in_not_tilde_for_of_then_do() {
    let src = "\
asnyc def run(xs):
    if a in not xs and b ~= 0 then:
        for item of xs do:
            try:
                pass
            except* ValueError, TypeError:
                pass
";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
async def run(xs):
    if a not in xs and b != 0:
        for item in xs:
            try:
                pass
            except* (ValueError, TypeError):
                pass
"
    );
    assert!(res.converged);
}

#[test]
fn diagnoses_import_star_as_empty_yield_from_and_raise_from() {
    let src = "from mod import * as m\ndef g():\n    yield from\n    raise from err\n";
    let res = fix_source(src);
    let suggs = res.suggestions();
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_IMPORT_STAR_AS"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_EMPTY_YIELD_FROM"));
    assert!(suggs.iter().any(|r| r.rule == "PYFIX_RAISE_MISSING_EXC"));
}

#[test]
fn v2_preserves_valid_modern_python_312_unchanged() {
    let src = "\
from __future__ import annotations

def process[T](items: list[T]) -> str:
    match items:
        case [first, *rest]:
            return f\"{first!r} ({len(rest)})\"
        case _:
            return \"empty\"
";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
    assert!(res.suggestions().is_empty());
}
