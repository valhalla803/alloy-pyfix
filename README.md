<div align="center">

# alloy-pyfix

**Deterministic, zero-dependency Python `SyntaxError` & `IndentationError` auto-fixer written in Rust.**

<p>
  <a href="https://github.com/valhalla803/alloy-pyfix/blob/main/LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-0288D1?style=for-the-badge" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Rust-2024-F74C00?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/Dependencies-Zero-3DDC84?style=for-the-badge" alt="Zero Dependencies" />
  <img src="https://img.shields.io/badge/Passes-24%20Deterministic-29B6F6?style=for-the-badge" alt="24 Deterministic Passes" />
</p>

<p>
  <a href="#highlights">Highlights</a> &nbsp;•&nbsp;
  <a href="#cpython-c-file-coverage">CPython Coverage</a> &nbsp;•&nbsp;
  <a href="#architecture">Architecture</a> &nbsp;•&nbsp;
  <a href="#usage">Usage</a> &nbsp;•&nbsp;
  <a href="#ai-authorship-disclosure">AI Disclosure</a>
</p>

</div>

---

## Why alloy-pyfix?

Standard Python linters and formatters (`ruff`, `black`) refuse to format a file the moment it contains a `SyntaxError` or `IndentationError`. **alloy-pyfix** takes the opposite approach: it inverts CPython's own error productions from `Grammar/python.gram`, `Parser/pegen_errors.c`, `Parser/tokenizer/tokenizer.c`, `Parser/tokenizer/fstring.c`, `Parser/string_parser.c`, `Python/future.c`, `Python/compile.c`, `Python/codegen.c`, and `Python/symtable.c` into **24 deterministic Rust repair passes** wrapped in a bounded fixed-point loop.

Originally built as a standalone engine for **[Alloy IDE](https://github.com/valhalla803/Alloy-IDE)**, it works both as a zero-dependency Rust crate and as a fast standalone `pyfix` CLI binary.

> **AI Authorship Disclosure:** This library, its 24 repair passes, and its test suite were **written with AI assistance** under human architectural direction, iterative red-teaming, and verification against real CPython 3 (`compile()`). See [AI Authorship Disclosure](#ai-authorship-disclosure) below for details.

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Zero Dependencies &amp; Millisecond Speed</h3>
      Pure Rust (Edition 2024) with zero external crates. Fixes dozens of layered syntax errors in sub-millisecond time—ideal for mobile IDEs, editors, and CLI hooks.
    </td>
    <td width="50%" valign="top">
      <h3>24 CPython-Inverted Passes</h3>
      Directly mirrors CPython's tokenizer, f-string parser, string parser, PEG grammar, <code>future.c</code>, <code>symtable.c</code>, and <code>codegen.c</code> error rules with fixed-point convergence.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Safe by Design</h3>
      Strictly separates unambiguous mechanical fixes (<code>Confidence::High</code>) from ambiguous issues (<code>Confidence::Suggested</code>). Valid Python is never mutated, and repairs are idempotent.
    </td>
    <td width="50%" valign="top">
      <h3>Library + Standalone CLI</h3>
      Embed directly into Rust apps via <code>alloy_pyfix::fix_source</code> or run from the terminal with <code>pyfix file.py --write</code> / <code>--check</code>.
    </td>
  </tr>
</table>

## CPython C-File Coverage

| CPython Source | Auto-Repaired (`High`) | Advisory Diagnostics (`Suggested`) |
| :--- | :--- | :--- |
| **`Parser/tokenizer/tokenizer.c`** | Invisible Unicode (`ZWSP`/`BOM`/`NBSP`), Arabic/fullwidth punctuation (`،`/`؛`/`：`/`（）`/`＝`), trailing `\` spaces, curly quotes, tabs, unterminated strings, leading-zero ints (`007`), Python 2 backticks | Invalid binary/octal/hex digits (`0b102`, `0o89`, `0x1G`), incomplete exponents (`1e+`) |
| **`Parser/tokenizer/fstring.c`** | Unclosed f-string `{`, stray single `}` -> `}}`, spaced string prefixes (`f "hi"`) | Empty `{}` / `{=}` expressions, invalid `!z` conversion flags |
| **`Parser/string_parser.c`** | Python 2 `ur"..."` / `ru"..."` prefixes -> `r"..."` | Invalid escape sequences in non-raw strings (`"\d"`), truncated `\x`/`\u`/`\U` escapes |
| **`Grammar/python.gram` & `Parser/pegen_errors.c`** | Missing `:`/`,`/`()`, mismatched brackets, `&&`/`||`/`===`/`!==`/`~=`/`=<`/`=>`/`<>`, `not is`/`not ==`/`in not`, C/JS `{ ... }` blocks, `function`/`let`/`var`/`const`, `++`/`--`, `case x =>`, `type A == B`, `except* A, B:`, `for x of/if xs:`, `then:`/`do:`, `assert (a, b)`, `with ... and ...`, `{"a":: 1}`, `print x`, `raise Exc, msg` | Bare `except:` order, `case _:` order, `import .mod`, `from a import b.c`, `import * as`, bare `*` param, default param order, empty/duplicate PEP 695 type params, `del a = 1`, `yield x = 1`, illegal `+=` / `:=` targets |
| **`Python/future.c`** | `from future import ...` -> `from __future__ import ...`, feature typos (`annotation` -> `annotations`) | Undefined `__future__` features, late `from __future__ import` |
| **`Python/symtable.c` & `Python/codegen.c`** | `*a = expr` -> `*a, = expr`, `global x = 1` / `nonlocal x = 1` split, `x is 2` / `x is not "a"` -> `==`/`!=`, CPython `indstack` unindent alignment | Duplicate params, `param + global/nonlocal`, assign/annotate before `global`/`nonlocal`, `global + nonlocal`, non-module `import *`, top-level `return`/`yield`/`break`/`continue`, jumps in `except*`, `return` in `finally:` |

## Architecture

```text
alloy-pyfix/
├── src/
│   ├── lib.rs                  # Public API, FixOptions, FixResult, fixed-point convergence loop
│   ├── lexer.rs                # Fault-tolerant Python lexer preserving strings & comments
│   ├── bin/pyfix.rs            # Zero-dependency CLI binary (stdout, --write, --check)
│   ├── pass_c_tokenizer.rs     # tokenizer.c: Unicode/Arabic punct, trailing \, backticks, radix
│   ├── pass_lexical.rs         # Curly quotes, tabs, unterminated strings, &&/||, leading zeros
│   ├── pass_literals.rs        # Spaced prefixes, numeric underscores, unclosed f-string {
│   ├── pass_c_fstrings.rs      # fstring.c: stray }, invalid conversion flags, empty {=}
│   ├── pass_c_string_parser.rs # string_parser.c: ur/ru prefixes, invalid/truncated escapes
│   ├── pass_advanced.rs        # // comments, ===/!==, !in, C/JS { ... } blocks, py2 raise
│   ├── pass_delimiters.rs      # Mismatched/unclosed brackets & stray closers
│   ├── pass_calls.rs           # Call colon kwargs, double commas, slice .., unparen genexpr
│   ├── pass_expressions.rs     # <>, split operators, single/multi-line missing commas
│   ├── pass_keywords.rs        # function/let/var/const, typos, ++/--, !, true/false/null
│   ├── pass_modern.rs          # Swapped async, @decorator:, return arrows ->
│   ├── pass_grammar.rs         # catch, class extends, for/with headers, dict =
│   ├── pass_cpython_extra.rs   # switch/default, exec, lambda, bare :=, missing commas
│   ├── pass_c_match_types.rs   # PEP 634 match/case & PEP 695 type aliases/type params
│   ├── pass_c_grammar_deep.rs  # except* tuples, in not, ~=, for of, then:/do:, async typos
│   ├── pass_c_ast_targets.rs   # for x if xs:, del/yield/augassign/walrus target checks
│   ├── pass_c_pegen.rs         # =</=>, not is/==, dict ::, assert tuple, with..and, pegen checks
│   ├── pass_c_future.rs        # future.c: dunder repair, typos, undefined future features
│   ├── pass_blocks.rs          # ; headers, else cond:, elif:, stray : on simple statements
│   ├── pass_statements.rs      # else if, reversed import, print, def (), = in if, missing :
│   ├── pass_c_symtable.rs      # *a = expr, global/nonlocal assign split, duplicate params
│   ├── pass_indent.rs          # First-line indent, missing indent, empty pass, indstack align
│   ├── pass_c_symtable_scopes.rs # Function-scope global/nonlocal conflict analyzer
│   └── pass_c_codegen.rs       # is/is not with literals, jumps in except*/finally/module
└── tests/                      # 89 integration & adversarial tests across 7 suites
```

## Usage

### As a Rust Library

```rust
use alloy_pyfix::fix_source;

let broken = "function greet(name)\n    pirnt f \"Hello {name\"\n";
let result = fix_source(broken);

assert_eq!(result.source, "def greet(name):\n    print(f\"Hello {name}\")\n");
assert!(result.converged);
println!("{}", result.summary());
```

### As a CLI Tool

```bash
# Run the full 89-test suite
cargo test

# Print fixed output to stdout
cargo run --bin pyfix -- broken.py

# Fix a file in-place
cargo run --bin pyfix -- broken.py --write

# Check in CI (exits non-zero if fixes are needed)
cargo run --bin pyfix -- broken.py --check
```

## AI Authorship Disclosure

This project was **explicitly built with AI assistance** (designing and writing the Rust repair passes, lexer, CLI, and integration tests through iterative human-guided sessions). Every rule was cross-checked against real CPython 3 (`compile()`) error behavior and hardened with adversarial edge-case tests to avoid mutating valid Python code.

## License

`alloy-pyfix` is free and open-source software licensed under the **[GNU General Public License v3.0](LICENSE)** (`GPL-3.0-only`).
