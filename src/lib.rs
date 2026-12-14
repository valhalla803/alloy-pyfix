//! `alloy-pyfix` v0.1.0 — Deterministic, zero-dependency Python `SyntaxError` & `IndentationError`
//! auto-fixer written in Rust (24 deterministic passes + fixed-point convergence).
//!
//! Built by inverting CPython's official error productions from:
//! - `Grammar/python.gram` (`invalid_*` PEG rules, PEP 634 `match`/`case`, PEP 695 `type`)
//! - `Parser/pegen_errors.c` (diagnostic hints & unclosed delimiter checks)
//! - `Parser/tokenizer/tokenizer.c`, `Parser/tokenizer/fstring.c`, & `Parser/string_parser.c`
//! - `Python/future.c`, `Python/compile.c`, `Python/codegen.c`, & `Python/symtable.c`

pub mod lexer;
pub mod pass_advanced;
pub mod pass_blocks;
pub mod pass_c_ast_targets;
pub mod pass_c_codegen;
pub mod pass_c_fstrings;
pub mod pass_c_future;
pub mod pass_c_grammar_deep;
pub mod pass_c_match_types;
pub mod pass_c_pegen;
pub mod pass_c_string_parser;
pub mod pass_c_symtable;
pub mod pass_c_symtable_scopes;
pub mod pass_c_tokenizer;
pub mod pass_calls;
pub mod pass_cpython_extra;
pub mod pass_delimiters;
pub mod pass_expressions;
pub mod pass_grammar;
pub mod pass_indent;
pub mod pass_keywords;
pub mod pass_lexical;
pub mod pass_literals;
pub mod pass_modern;
pub mod pass_statements;

/// Confidence level for a syntax repair or diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    /// Unambiguous mechanical fix applied automatically to the source.
    High,
    /// Ambiguous issue reported as a diagnostic without mutating code.
    Suggested,
}

/// Record of a single applied fix or diagnostic emitted by the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixRecord {
    /// 1-based line number where the fix or diagnostic applies.
    pub line: usize,
    /// Stable rule identifier (e.g. `"PYFIX_MISSING_COLON"`).
    pub rule: &'static str,
    /// Human-readable description of what was fixed or detected.
    pub message: String,
    /// Whether this record was auto-applied (`High`) or advisory (`Suggested`).
    pub confidence: Confidence,
}

/// Configuration options controlling which repair passes run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixOptions {
    pub fix_c_tokenizer: bool,
    pub fix_tabs: bool,
    pub fix_unterminated_strings: bool,
    pub fix_c_logic_ops: bool,
    pub fix_literals: bool,
    pub fix_c_fstrings: bool,
    pub fix_c_string_parser: bool,
    pub fix_advanced: bool,
    pub fix_delimiters: bool,
    pub fix_calls: bool,
    pub fix_expressions: bool,
    pub fix_keywords: bool,
    pub fix_modern: bool,
    pub fix_grammar: bool,
    pub fix_cpython_extra: bool,
    pub fix_c_match_types: bool,
    pub fix_c_grammar_deep: bool,
    pub fix_c_ast_targets: bool,
    pub fix_c_pegen: bool,
    pub fix_c_future: bool,
    pub fix_blocks: bool,
    pub fix_statements: bool,
    pub fix_c_symtable: bool,
    pub fix_indentation: bool,
    pub fix_c_symtable_scopes: bool,
    pub fix_c_codegen: bool,
    /// Maximum fixed-point iterations (default: 3).
    pub max_iterations: usize,
}

impl Default for FixOptions {
    fn default() -> Self {
        Self {
            fix_c_tokenizer: true,
            fix_tabs: true,
            fix_unterminated_strings: true,
            fix_c_logic_ops: true,
            fix_literals: true,
            fix_c_fstrings: true,
            fix_c_string_parser: true,
            fix_advanced: true,
            fix_delimiters: true,
            fix_calls: true,
            fix_expressions: true,
            fix_keywords: true,
            fix_modern: true,
            fix_grammar: true,
            fix_cpython_extra: true,
            fix_c_match_types: true,
            fix_c_grammar_deep: true,
            fix_c_ast_targets: true,
            fix_c_pegen: true,
            fix_c_future: true,
            fix_blocks: true,
            fix_statements: true,
            fix_c_symtable: true,
            fix_indentation: true,
            fix_c_symtable_scopes: true,
            fix_c_codegen: true,
            max_iterations: 3,
        }
    }
}

/// Output of running `alloy-pyfix` on Python source code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixResult {
    /// Resulting Python source after fixed-point convergence of all enabled passes.
    pub source: String,
    /// Ordered list of all applied fixes and deduplicated advisory diagnostics.
    pub records: Vec<FixRecord>,
    /// Number of pipeline iterations executed.
    pub iterations: usize,
    /// `true` if the output reached a fixed point within `max_iterations`.
    pub converged: bool,
}

impl FixResult {
    /// Returns `true` if any high-confidence fix modified the source.
    pub fn changed(&self) -> bool {
        self.records.iter().any(|r| r.confidence == Confidence::High)
    }

    /// Number of high-confidence fixes applied.
    pub fn applied_count(&self) -> usize {
        self.records
            .iter()
            .filter(|r| r.confidence == Confidence::High)
            .count()
    }

    /// Returns all advisory (`Suggested`) diagnostics that require human review.
    pub fn suggestions(&self) -> Vec<&FixRecord> {
        self.records
            .iter()
            .filter(|r| r.confidence == Confidence::Suggested)
            .collect()
    }

    /// Compact one-line summary suitable for an IDE toast notification.
    pub fn summary(&self) -> String {
        let count = self.applied_count();
        if count == 0 {
            return "No Python syntax fixes needed".to_string();
        }
        let first = self
            .records
            .iter()
            .find(|r| r.confidence == Confidence::High)
            .map(|r| r.message.as_str())
            .unwrap_or("syntax fix");
        if count == 1 {
            format!("Fixed: {first}")
        } else {
            format!("Fixed {count} syntax issues ({first}, ...)")
        }
    }
}

/// Runs all default repair passes on `input` until fixed-point convergence.
pub fn fix_source(input: &str) -> FixResult {
    fix_source_with_options(input, FixOptions::default())
}

/// Runs the configured repair passes on `input` in a bounded fixed-point loop.
pub fn fix_source_with_options(input: &str, opts: FixOptions) -> FixResult {
    let mut current = normalize_line_endings(input);
    let max_iter = opts.max_iterations.max(1);
    let mut high_records: Vec<FixRecord> = Vec::new();
    let mut final_suggestions: Vec<FixRecord> = Vec::new();
    let mut iterations = 0usize;
    let mut converged = false;

    for _ in 0..max_iter {
        iterations += 1;
        let mut iter_records = Vec::new();
        let next = run_single_iteration(&current, opts, &mut iter_records);

        let (highs, suggs): (Vec<FixRecord>, Vec<FixRecord>) = iter_records
            .into_iter()
            .partition(|r| r.confidence == Confidence::High);

        let changed = next != current;
        current = next;
        high_records.extend(highs);
        final_suggestions = suggs;

        if !changed {
            converged = true;
            break;
        }
    }

    high_records.extend(final_suggestions);
    FixResult {
        source: current,
        records: high_records,
        iterations,
        converged,
    }
}

fn run_single_iteration(input: &str, opts: FixOptions, records: &mut Vec<FixRecord>) -> String {
    let mut current = input.to_string();

    if opts.fix_c_tokenizer {
        current = pass_c_tokenizer::run(&current, records);
    }
    if opts.fix_tabs || opts.fix_unterminated_strings || opts.fix_c_logic_ops {
        current = pass_lexical::run(&current, opts, records);
    }
    if opts.fix_literals {
        current = pass_literals::run(&current, records);
    }
    if opts.fix_c_fstrings {
        current = pass_c_fstrings::run(&current, records);
    }
    if opts.fix_c_string_parser {
        current = pass_c_string_parser::run(&current, records);
    }
    if opts.fix_advanced {
        current = pass_advanced::run(&current, records);
    }
    if opts.fix_delimiters {
        current = pass_delimiters::run(&current, records);
    }
    if opts.fix_calls {
        current = pass_calls::run(&current, records);
    }
    if opts.fix_expressions {
        current = pass_expressions::run(&current, records);
    }
    if opts.fix_keywords {
        current = pass_keywords::run(&current, records);
    }
    if opts.fix_modern {
        current = pass_modern::run(&current, records);
    }
    if opts.fix_grammar {
        current = pass_grammar::run(&current, records);
    }
    if opts.fix_cpython_extra {
        current = pass_cpython_extra::run(&current, records);
    }
    if opts.fix_c_match_types {
        current = pass_c_match_types::run(&current, records);
    }
    if opts.fix_c_grammar_deep {
        current = pass_c_grammar_deep::run(&current, records);
    }
    if opts.fix_c_ast_targets {
        current = pass_c_ast_targets::run(&current, records);
    }
    if opts.fix_c_pegen {
        current = pass_c_pegen::run(&current, records);
    }
    if opts.fix_c_future {
        current = pass_c_future::run(&current, records);
    }
    if opts.fix_blocks {
        current = pass_blocks::run(&current, records);
    }
    if opts.fix_statements {
        current = pass_statements::run(&current, records);
    }
    if opts.fix_c_symtable {
        current = pass_c_symtable::run(&current, records);
    }
    if opts.fix_indentation {
        current = pass_indent::run(&current, records);
    }
    if opts.fix_c_symtable_scopes {
        current = pass_c_symtable_scopes::run(&current, records);
    }
    if opts.fix_c_codegen {
        current = pass_c_codegen::run(&current, records);
    }

    current
}

fn normalize_line_endings(input: &str) -> String {
    if input.contains('\r') {
        input.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        input.to_string()
    }
}
