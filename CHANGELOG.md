# Changelog

All notable changes to `alloy-pyfix` are documented in this file.

## [0.1.1] — Unclosed Delimiter Sibling-Statement Fix
- **`pass_delimiters`**: Close genuinely unclosed `(`, `[`, `{` at line end before sibling expression/call/assignment statements at the same or outer indentation level (e.g., `numbers = [1, 2, 3, 4\nprint(numbers)` -> `numbers = [1, 2, 3, 4]\nprint(numbers)` and `calc.add(10, 20\ncalc.show_history()` -> `calc.add(10, 20)\ncalc.show_history()`), guarded by continuation-token checks and forward delimiter-balance lookahead so valid multi-line expressions remain untouched.
- **Tests**: Added regression tests for sibling-statement delimiter closing and valid multi-line preservation (93 tests total).

## [0.1.0] — Initial Public Release
- **24 deterministic repair passes** with a bounded fixed-point convergence loop (`max_iterations = 3`) and zero external dependencies.
- **CPython C-file inversions**:
  - `Parser/tokenizer/tokenizer.c` (`pass_c_tokenizer`, `pass_lexical`, `pass_literals`): Unicode/Arabic/fullwidth punctuation, ZWSP/BOM/NBSP, trailing `\` spaces, curly quotes, tabs, unterminated strings, leading-zero ints, Python 2 backticks, radix/exponent diagnostics.
  - `Parser/tokenizer/fstring.c` & `Parser/string_parser.c` (`pass_c_fstrings`, `pass_c_string_parser`): stray `}`, unclosed `{`, `ur`/`ru` prefixes, invalid escape sequences & truncated hex escapes.
  - `Grammar/python.gram` & `Parser/pegen_errors.c` (`pass_advanced`, `pass_delimiters`, `pass_calls`, `pass_expressions`, `pass_keywords`, `pass_modern`, `pass_grammar`, `pass_cpython_extra`, `pass_c_match_types`, `pass_c_grammar_deep`, `pass_c_ast_targets`, `pass_c_pegen`, `pass_blocks`, `pass_statements`): brackets, commas, colons, C/JS/Python 2 constructs, PEP 634 `match`/`case`, PEP 695 `type`/type params, `except*`, `for of/if`, `then:`/`do:`, `assert (a, b)`, `with ... and ...`, and target diagnostics.
  - `Python/future.c`, `Python/symtable.c`, `Python/compile.c`, & `Python/codegen.c` (`pass_c_future`, `pass_c_symtable`, `pass_indent`, `pass_c_symtable_scopes`, `pass_c_codegen`): `__future__` repairs, `*a = expr`, `global`/`nonlocal` assignment splits, `indstack` alignment, function-scope conflict analyzer, `is`/`is not` with literals, and `except*`/`finally` jump checks.
- **Standalone CLI (`pyfix`)**: supports stdout, `--write`, and `--check`.
- **89 integration & adversarial tests** across 7 test suites.
