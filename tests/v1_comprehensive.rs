//! Comprehensive v0.5.0 -> v1.0.0 integration & convergence test suite.

use alloy_pyfix::fix_source;

// --- v0.5.0: Calls, arguments, slices, duplicate commas ---

#[test]
fn v050_fixes_call_colon_kwargs_without_touching_def_annotations() {
    let src = "def f(a: int, b: str) -> None:\n    print(sep: \",\", end: \"\\n\")";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "def f(a: int, b: str) -> None:\n    print(sep=\",\", end=\"\\n\")"
    );
}

#[test]
fn v050_fixes_double_commas_and_slice_dotdot() {
    let src = "nums = [1,, 2,, 3]\nsub = nums[1..3]";
    let res = fix_source(src);
    assert_eq!(res.source, "nums = [1, 2, 3]\nsub = nums[1:3]");
}

#[test]
fn v050_preserves_ellipsis_in_subscript() {
    let src = "x = arr[...]";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn v050_fixes_unparenthesized_genexpr_in_call() {
    let src = "total = sum(x * 2 for x in nums, 0)";
    let res = fix_source(src);
    assert_eq!(res.source, "total = sum((x * 2 for x in nums), 0)");
}

#[test]
fn v050_diagnoses_pos_after_kw_and_duplicate_kw() {
    let src = "foo(a=1, 2)\nbar(x=1, x=2)";
    let res = fix_source(src);
    let rules: Vec<&str> = res.suggestions().iter().map(|r| r.rule).collect();
    assert!(rules.contains(&"PYFIX_POS_AFTER_KW"));
    assert!(rules.contains(&"PYFIX_DUPLICATE_KWARG"));
}

// --- v0.6.0: Async, decorators, return arrows, diagnostics ---

#[test]
fn v060_fixes_swapped_async_and_decorator_colon() {
    let src = "\
@staticmethod:
def async fetch(url) => str:
    with async client() as c:
        for async item in c:
            return item";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
@staticmethod
async def fetch(url) -> str:
    async with client() as c:
        async for item in c:
            return item"
    );
}

#[test]
fn v060_fixes_spaced_return_arrow() {
    let src = "def calc(x: int) - > int:\n    return x";
    let res = fix_source(src);
    assert_eq!(res.source, "def calc(x: int) -> int:\n    return x");
}

#[test]
fn v060_diagnoses_top_level_await_literal_assign_and_chained_aug() {
    let src = "await fetch()\n5 = x\na += b += 1";
    let res = fix_source(src);
    let rules: Vec<&str> = res.suggestions().iter().map(|r| r.rule).collect();
    assert!(rules.contains(&"PYFIX_AWAIT_OUTSIDE_ASYNC"));
    assert!(rules.contains(&"PYFIX_ASSIGN_TO_LITERAL"));
    assert!(rules.contains(&"PYFIX_CHAINED_AUG_ASSIGN"));
}

// --- v0.7.0: String prefixes, numeric underscores, f-string braces ---

#[test]
fn v070_fixes_spaced_string_prefixes() {
    let src = "a = f \"hello {name}\"\nb = r \"\\d+\"";
    let res = fix_source(src);
    assert_eq!(res.source, "a = f\"hello {name}\"\nb = r\"\\d+\"");
}

#[test]
fn v070_fixes_numeric_underscores() {
    let src = "n = 1__000_000_\nk = 100_";
    let res = fix_source(src);
    assert_eq!(res.source, "n = 1_000_000\nk = 100");
}

#[test]
fn v070_fixes_unclosed_fstring_brace() {
    let src = "msg = f\"count={n\"";
    let res = fix_source(src);
    assert_eq!(res.source, "msg = f\"count={n}\"");
}

#[test]
fn v070_preserves_escaped_double_braces_in_fstring() {
    let src = "msg = f\"{{literal}} {x}\"";
    let res = fix_source(src);
    assert_eq!(res.source, src);
    assert!(!res.changed());
}

#[test]
fn v070_diagnoses_incomplete_radix_and_invalid_prefix() {
    let src = "x = 0x\ny = fb\"hi\"";
    let res = fix_source(src);
    let rules: Vec<&str> = res.suggestions().iter().map(|r| r.rule).collect();
    assert!(rules.contains(&"PYFIX_INCOMPLETE_RADIX"));
    assert!(rules.contains(&"PYFIX_INVALID_STR_PREFIX"));
}

// --- v0.8.0: Control flow & block punctuation ---

#[test]
fn v080_fixes_else_with_cond_elif_no_cond_and_semicolon_headers() {
    let src = "\
if x > 10;
    print(1)
else x > 5;
    print(2)
elif:
    print(0)";
    let res = fix_source(src);
    assert_eq!(
        res.source,
        "\
if x > 10:
    print(1)
elif x > 5:
    print(2)
else:
    print(0)"
    );
}

#[test]
fn v080_removes_stray_colon_on_simple_statements() {
    let src = "def f():\n    if ok:\n        pass:\n    return 1:";
    let res = fix_source(src);
    assert_eq!(res.source, "def f():\n    if ok:\n        pass\n    return 1");
}

// --- v0.9.0 & v1.0.0: Fixed-point convergence on cascading multi-layer errors ---

#[test]
fn v090_converges_on_cascading_multi_layer_script() {
    let broken = "\
// full cascading test
import os sys
@staticmethod:
def async process(items) => int;
    let total = 000
    for (x in items[0..5]) {
        if x === 1 && !false;
            total++
        else x = 2;
            total += 2
        elif:
            pass:
    }
    msg = f \"done={total
    pirnt msg
    retrun total:";
    let res = fix_source(broken);
    assert!(res.converged);
    assert!(res.iterations <= 3);
    assert_eq!(
        res.source,
        "\
# full cascading test
import os, sys
@staticmethod
async def process(items) -> int:
    total = 0
    for x in items[0:5]:
        if x == 1 and not False:
            total += 1
        elif x == 2:
            total += 2
        else:
            pass
    msg = f\"done={total}\"
    print(msg)
    return total"
    );
    // Verify strict idempotency on second call.
    let again = fix_source(&res.source);
    assert_eq!(again.source, res.source);
    assert!(!again.changed());
}
