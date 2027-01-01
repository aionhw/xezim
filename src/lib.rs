//! xezim — SystemVerilog bytecode interpreter.
//!
//! Parsing, elaboration, and shared runtime primitives live in the
//! sibling `xezim-core` crate. This crate adds the event-driven
//! interpreter (`simulator`) and bytecode IR (`bytecode`).
//!
//! For ahead-of-time native compilation, use the `xezim-b` crate.

#[macro_use]
mod stdio;

/// Internal engine chatter (`[PHASE]` timings, end-of-run `[PROF]`/`[FUSE]`
/// counters, compile-time optimisation notes) goes through this instead of
/// `eprintln!`: it prints only when [`verbose`] is on, so a default run shows
/// just the design's output, warnings/errors and the final result line.
macro_rules! chatter {
    ($($arg:tt)*) => {
        if $crate::verbose() {
            eprintln!($($arg)*);
        }
    };
}

static VERBOSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PROFILE_REPORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Enable the ranked profiling report for subsequently constructed simulators.
pub fn set_profile_report(on: bool) {
    PROFILE_REPORT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the CLI flag or the environment requests the profiling report.
pub fn profile_report_enabled() -> bool {
    PROFILE_REPORT.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var("XEZIM_PROFILE_REPORT").as_deref() == Ok("1")
}

/// Turn internal engine chatter on or off (see `chatter!`). The CLI enables
/// it for `--verbose`, `--profile`, `--sim-debug`, `XEZIM_VERBOSE=1` and the
/// profiling switches `XEZIM_PROFILE_REPORT=1` / `XEZIM_PROFILE_TIMING=1`.
pub fn set_verbose(on: bool) {
    VERBOSE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether internal engine chatter is printed.
pub fn verbose() -> bool {
    VERBOSE.load(std::sync::atomic::Ordering::Relaxed)
}

/// `XEZIM_RSS_TRACE=1`: print the process's resident memory (current and
/// high-water mark, from `/proc/self/status`) at a pipeline milestone. Peak
/// RSS is a construction-time number on large designs, so attributing it
/// needs the curve between phases, not just the final maximum.
pub fn rss_trace(label: &str) {
    xezim_core::oom_trace::checkpoint(label, &[]);
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("XEZIM_RSS_TRACE").is_some()) {
        return;
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |key: &str| -> u64 {
        status
            .lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    eprintln!(
        "[RSS] {:<40} cur={:>6} MB  peak={:>6} MB",
        label,
        field("VmRSS:") / 1024,
        field("VmHWM:") / 1024
    );
}

pub mod benchw;
pub mod compiler;
pub mod dpi_sources;
pub mod env_vars;
pub mod hier_ref_lint;
pub mod intra_delay;
pub mod should_fail_lint;
pub mod static_array_bounds;
pub mod type_lint;
pub mod ucis;

use xezim_core::elaborate;

// Re-export xezim-core surface so existing `xezim::...` paths keep working.
pub use xezim_core::{
    LibraryCli, LibraryMacroCarry, ModuleTimescaleCli, ParseResult, SourceDefinition,
    XEZIM_BYTECODE_MAGIC, adopted_lib_files, ast, diagnostics, lexer, log_eprintln, log_println,
    parse, parse_and_elaborate_multi, parse_str, preprocess_adopted_lib, preprocessor,
    progress_clear, progress_status, read_compiled, render_parse_diagnostics, set_compile_verbose,
    set_implicit_net_warn, set_library_cli, set_module_timescale_cli, set_strict_top, sv_parser,
    tokenize_file, write_compiled,
};

static PREPROCESSED_STASH: std::sync::Mutex<Option<xezim_core::PreprocessedSources>> =
    std::sync::Mutex::new(None);

/// Hand a finished preprocessing pass over the design to the next
/// `simulate_multi` call, which reuses it when its inputs match exactly
/// (otherwise it preprocesses afresh).
pub fn stash_preprocessed(pre: xezim_core::PreprocessedSources) {
    if let Ok(mut slot) = PREPROCESSED_STASH.lock() {
        *slot = Some(pre);
    }
}

fn take_preprocessed(
    sources: &[String],
    source_paths: &[String],
    include_dirs: &[String],
    defines: &[(String, Option<String>)],
) -> Option<xezim_core::PreprocessedSources> {
    PREPROCESSED_STASH
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .filter(|p| p.matches(sources, source_paths, include_dirs, defines))
}

/// Content-addressed cache for elaborated designs. The payload uses the
/// versioned `.xezbc` format, so cache hits skip parsing and elaboration while
/// runtime state is still rebuilt for each simulation.
#[derive(Clone, Debug)]
pub struct DesignCacheConfig {
    pub directory: std::path::PathBuf,
    /// CLI semantics not represented directly by the preprocessed sources.
    pub semantic_salt: String,
    /// Library files that may be adopted on demand during elaboration.
    pub dependency_files: Vec<std::path::PathBuf>,
}

static DESIGN_CACHE_CONFIG: std::sync::OnceLock<std::sync::Mutex<Option<DesignCacheConfig>>> =
    std::sync::OnceLock::new();

/// Enable or disable the elaborated-design cache for subsequent library calls.
/// The library stays cache-free unless an embedding application opts in.
pub fn set_design_cache(config: Option<DesignCacheConfig>) {
    let cell = DESIGN_CACHE_CONFIG.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut slot) = cell.lock() {
        *slot = config;
    }
}

fn design_cache_config() -> Option<DesignCacheConfig> {
    DESIGN_CACHE_CONFIG
        .get()
        .and_then(|cell| cell.lock().ok().and_then(|slot| slot.clone()))
}

/// Deterministic 128-bit content hash. This is a cache key, not a security
/// boundary. Length framing prevents ambiguous concatenations.
struct CacheHash {
    a: u64,
    b: u64,
}

impl CacheHash {
    fn new() -> Self {
        Self {
            a: 0xcbf29ce484222325,
            b: 0x84222325cbf29ce4,
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.a ^= bytes.len() as u64;
        self.a = self.a.wrapping_mul(0x100000001b3);
        self.b ^= (bytes.len() as u64).rotate_left(31);
        self.b = self.b.wrapping_mul(0x9e3779b185ebca87);
        for &byte in bytes {
            self.a ^= byte as u64;
            self.a = self.a.wrapping_mul(0x100000001b3);
            self.b ^= (byte as u64).wrapping_add(0x9d);
            self.b = self.b.wrapping_mul(0x9e3779b185ebca87);
        }
    }

    fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    fn finish(&self) -> String {
        format!("{:016x}{:016x}", self.a, self.b)
    }
}

fn design_cache_key(
    config: &DesignCacheConfig,
    sources: &[String],
    source_paths: &[String],
    top_module_name: Option<&str>,
    include_dirs: &[String],
    defines: &[(String, Option<String>)],
    pre: Option<&xezim_core::PreprocessedSources>,
) -> (
    String,
    Vec<String>,
    Vec<Option<sv_parser::source_map::LineMap>>,
) {
    design_cache_key_for(
        config,
        sources,
        source_paths,
        top_module_name,
        include_dirs,
        defines,
        pre,
        xezim_core::library_macro_carry(),
    )
}

/// `design_cache_key` under the library macro mode `macro_carry`.
#[allow(clippy::too_many_arguments)]
fn design_cache_key_for(
    config: &DesignCacheConfig,
    sources: &[String],
    source_paths: &[String],
    top_module_name: Option<&str>,
    include_dirs: &[String],
    defines: &[(String, Option<String>)],
    pre: Option<&xezim_core::PreprocessedSources>,
    macro_carry: xezim_core::LibraryMacroCarry,
) -> (
    String,
    Vec<String>,
    Vec<Option<sv_parser::source_map::LineMap>>,
) {
    let mut hash = CacheHash::new();
    hash.bytes(XEZIM_BYTECODE_MAGIC);
    // Re-elaborate cached port defaults, switch terminals and timed expect statements.
    hash.text("port-defaults-switch-slices-expect-ranges-v2");
    // §23.9, §27.4: generated continuous assignments retain the bound delay operands.
    hash.text("class-scope-member-marker-v1");
    hash.text("generate-continuous-delay-binding-v1");
    // §7.4.1, §23.3.3: an input port whose actual presents a different
    // packed shape keeps its own net; re-elaborate designs cached before
    // the shape guard (core #461).
    hash.text("port-actual-packed-shape-guard-v1");
    hash.text("constant-enum-cast-width-and-lazy-nettype-array-drivers-v2");
    // Re-elaborate designs validated before duplicate package/typedef/interface
    // diagnostics (§3.13, §6.18, §25.3, §26.2) were added.
    hash.text("qualified-package-array-storage-and-pr-validation-v3");
    // §6.20.2, §27.5: preserve resolved parameter bounds and generated types.
    hash.text("scoped-value-parameter-types-v4");
    // §11.2.1/§27.5: validate folded indices in package parameter generate conditions.
    hash.text("scoped-generate-constant-selects-v1");
    hash.text("constant-methods-v1");
    // §6.8/§7.2.1: cached initial values include the state domain of packed members.
    hash.text("packed-struct-member-array-defaults-v1");
    // §6.10/§26.3: cached instance port connections retain their enum label binding.
    hash.text("port-actual-enum-labels-v1");
    // §26.3: cached expressions retain the scope of imported enum members.
    hash.text("imported-enum-value-scope-v1");
    hash.text("unpacked-concat-packed-elements-v1");
    hash.text("macro-string-quotes-v1");
    hash.text("static-initializers-for-collections-of-fixed-rows-v1");
    // §3.12.1, §20.6.2: re-elaborate library units and implicit port widths.
    hash.text("library-unit-and-implicit-port-widths-v1");
    // §25.3, §26.3: validate interface connections and wildcard references.
    hash.text("interface-port-and-wildcard-validation-v1");
    hash.bytes(&[sv_parser::strict_checks() as u8]);
    // §5.6.1, §23.6: distinguish escaped ports from hierarchical paths.
    hash.text("escaped-port-path-resolution-v1");
    hash.text("class-arguments-v1");
    // Revalidate constructor arguments and refresh packed port layouts and folded $itor.
    hash.text("constructor-arguments-packed-port-layout-itor-v1");
    // §23.3.2: re-elaborate so the warning for a port left out of a
    // connection list and parser warnings are recorded for replay;
    // §11.4.13: constant `inside` now folds.
    hash.text("omitted-port-warning-constant-inside-v1");
    // Discard entries that may have been built with unkeyed power intent.
    hash.text("upf-cache-exclusion-v1");
    // §8.10: the static-method lint runs only on a cache miss, and it now
    // scopes foreach/for-init loop variables (and scans case patterns), so
    // it rejects some designs an older entry accepted — re-lint them.
    hash.text("static-method-loop-shadow-lint-v1");
    hash.text("udp-terminals-v1");
    // §21.2.1.3: prepared bytecode's `$sformatf` segments carry a zero-pad flag.
    hash.text("format-template-zero-pad-v1");
    // Refresh nested definitions, named generate ports, array defaults and
    // the driver strengths of static resistive switch networks.
    hash.text("nested-definitions-array-ports-resistive-drivers-v1");
    hash.text("nested-interface-clocks-constant-members-array-conditionals-v1");
    hash.text("constant-arithmetic-and-associative-keys-v1");
    hash.text("event-actuals-v1");
    // §7.4.2, §8.9: a static class array records the direction of every dimension.
    hash.text("declared-queries-and-conditional-types-v1");
    // Annex E: modules carry the delay mode of their `delay_mode_*` directive.
    hash.text("delay-mode-directives-v1");
    // §8.7, §8.14: recheck constructors and the declared type of chained receivers.
    hash.text("class-receiver-validation-v1");
    // §33.4: a configuration named as the top binds the design it configures.
    hash.text("config-declarations-v1");
    // §23.8: a hierarchical name's first scope is searched upward only.
    hash.text("upward-path-heads-v1");
    hash.text(env!("CARGO_PKG_VERSION"));
    hash.text(&config.semantic_salt);
    hash.bytes(&xezim_core::elaborate::max_packed_width().to_le_bytes());
    hash.text(top_module_name.unwrap_or(""));
    // An elaboration with unobserved-port elision on leaves nets out, so it
    // must not serve a run that may observe them.
    hash.bytes(&[xezim_core::elaborate::port_elision_requested() as u8]);
    hash.bytes(&[xezim_core::elaborate::vpi_net_drivers() as u8]);
    // Prepared gate entries bake in the structural delay mode.
    hash.bytes(&[compiler::simulator::delay_mode()]);
    // ...and whether a self-latching `always` block runs a second time.
    hash.bytes(&[compiler::simulator::always_rerun_late_inputs() as u8]);
    // ...and whether an explicit zero delay updates late in the Active region.
    hash.bytes(&[compiler::simulator::late_zero_delays() as u8]);
    // A run that downgraded driver conflicts to warnings must not serve one
    // that reports them as errors.
    hash.bytes(&[xezim_core::elaborate::relax_driver_conflicts() as u8]);
    // §6.21: the accepted initializer's lifetime changes elaboration.
    hash.bytes(&[xezim_core::elaborate::relax_implicit_static() as u8]);
    hash.bytes(&[xezim_core::elaborate::verilog_2005_initializers() as u8]);
    // §21.2.1.3: prepared `$sformatf` templates carry the leading-zero
    // flag, and `--relax-format-zero-pad` decides whether a decimal
    // zero-fills or space-pads — a cached design must not serve the
    // other mode.
    hash.bytes(&[compiler::simulator::relax_format_zero_pad() as u8]);
    // §6.22.5: whether class-handle→integral casts are accepted (relax) or
    // rejected (strict) changes which designs elaborate, so a cached design
    // must not serve the other mode.
    hash.bytes(&[compiler::simulator::relax_class_handle_cast() as u8]);
    // An opt-in parser relaxation or keyword set accepts other source.
    for f in sv_parser::relax_flags() {
        hash.bytes(&[f.get() as u8]);
    }
    hash.bytes(&[sv_parser::lexer::scanner::default_keywords_key()]);
    // A `.v` file is read with the Verilog-2005 keyword set and a `.sv`
    // file as SystemVerilog (§22.14); the source paths hashed below carry
    // the extensions (library dependency paths and preprocessed
    // `include` text are hashed below too), this byte carries a forced
    // `-sv`/`--v2001` mode, and `default_keywords_key` above carries an
    // explicit `--keywords` choice. The text invalidates entries cached
    // before the per-file mode (v2: the `.v` default is 1364-2005).
    hash.text("per-file-language-mode-v2");
    hash.text("property-precedence-v1");
    hash.bytes(&[sv_parser::lexer::scanner::language_mode_override_key()]);
    // The macros a `-v`/`-y` library file starts from select its `ifdef`
    // branches and expand its macro uses.
    hash.bytes(&[macro_carry as u8]);

    // Invalidate after a local rebuild even when the package version did not
    // change, since the executable may contain elaboration fixes.
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(meta) = std::fs::metadata(exe) {
            hash.bytes(&meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified() {
                if let Ok(age) = modified.duration_since(std::time::UNIX_EPOCH) {
                    hash.bytes(&age.as_nanos().to_le_bytes());
                }
            }
        }
    }

    // Hash the same preprocessed text that elaboration sees. This makes
    // nested `include contents part of the key without scanning unrelated
    // files in broad include search directories.
    let mut pp = preprocessor::Preprocessor::new();
    for dir in include_dirs {
        pp.add_include_dir(std::path::PathBuf::from(dir));
        hash.text(dir);
    }
    for (name, value) in defines {
        pp.define_command_line(
            name.clone(),
            preprocessor::MacroDef {
                name: name.clone(),
                params: None,
                body: value.clone().unwrap_or_default(),
            },
        );
        hash.text(name);
        hash.text(value.as_deref().unwrap_or(""));
    }
    // Keep the per-file preprocessed text: on a cache HIT the caller feeds
    // it back into `elab.source_texts` so runtime diagnostics (e.g. the
    // zero-delay stall report) resolve spans to `file:line` exactly as a
    // fresh parse would — the artifact itself skips the (large) texts.
    // `begin_top_level_file` matches the parse-time preprocessor state.
    let mut preprocessed_texts: Vec<String> = Vec::with_capacity(sources.len());
    let mut line_maps = Vec::with_capacity(sources.len());
    if let Some(pre) = pre {
        // Same text a fresh pass would produce (`matches` checked the
        // inputs); the caller keeps ownership for elaboration.
        for (idx, text) in pre.texts.iter().enumerate() {
            hash.text(source_paths.get(idx).map_or("", String::as_str));
            hash.text(text);
        }
    } else {
        for (idx, source) in sources.iter().enumerate() {
            let source_path = source_paths.get(idx).map(std::path::PathBuf::from);
            hash.text(source_paths.get(idx).map_or("", String::as_str));
            pp.begin_top_level_file();
            let text = pp.preprocess_file(source, source_path.as_deref());
            hash.text(&text);
            preprocessed_texts.push(text);
            line_maps.push(pp.take_line_map());
        }
    }

    let mut dependencies = config.dependency_files.clone();
    dependencies.sort();
    dependencies.dedup();
    if dependencies.is_empty() {
        return (hash.finish(), preprocessed_texts, line_maps);
    }
    // A library file starts from the command-line defines, or with
    // `--carry-src-macros`/`--carry-lib-macros` from the primary files'
    // macros, which may have emitted no text there (a primary header's,
    // function-like definitions). Under `--carry-lib-macros` it also starts
    // from the macros of the library files read before it, in an order only
    // elaboration knows; this text leaves those out.
    let (inherited, cli_names) = if macro_carry == xezim_core::LibraryMacroCarry::None {
        let mut cli_pp = preprocessor::Preprocessor::new();
        for (name, value) in defines {
            cli_pp.define_command_line(
                name.clone(),
                preprocessor::MacroDef {
                    name: name.clone(),
                    params: None,
                    body: value.clone().unwrap_or_default(),
                },
            );
        }
        (std::borrow::Cow::Owned(cli_pp.snapshot_defines()), cli_pp.command_line_names().clone())
    } else if let Some(source) = pre {
        (std::borrow::Cow::Borrowed(&source.macro_defines), source.command_line_names.clone())
    } else {
        (std::borrow::Cow::Owned(pp.snapshot_defines()), pp.command_line_names().clone())
    };
    for path in dependencies {
        hash.text(&path.to_string_lossy());
        match std::fs::read(&path) {
            Ok(bytes) => {
                let source = String::from_utf8_lossy(&bytes);
                let mut dep_pp = preprocessor::Preprocessor::new();
                for dir in include_dirs {
                    dep_pp.add_include_dir(std::path::PathBuf::from(dir));
                }
                dep_pp.inherit_defines(&inherited, &cli_names);
                hash.text(&dep_pp.preprocess_file(&source, Some(&path)));
            }
            Err(err) => hash.text(&format!("<unreadable:{:?}>", err.kind())),
        }
    }
    (hash.finish(), preprocessed_texts, line_maps)
}

fn read_design_cache(config: &DesignCacheConfig, key: &str) -> Option<elaborate::ElaboratedModule> {
    let path = config.directory.join(format!("{}.xezbc", key));
    if !path.is_file() {
        chatter!("[CACHE] miss {}", key);
        return None;
    }
    match read_compiled(path.to_string_lossy().as_ref()) {
        Ok(Some(elab)) => {
            chatter!("[CACHE] hit {} ({})", key, path.display());
            Some(elab)
        }
        Ok(None) => {
            eprintln!("[CACHE] invalid artifact {}; rebuilding", path.display());
            let _ = std::fs::remove_file(path);
            None
        }
        Err(err) => {
            eprintln!(
                "[CACHE] cannot load {}: {}; rebuilding",
                path.display(),
                err
            );
            let _ = std::fs::remove_file(path);
            None
        }
    }
}

fn write_design_cache(
    config: &DesignCacheConfig,
    key: &str,
    elab: &mut elaborate::ElaboratedModule,
) {
    if let Err(err) = std::fs::create_dir_all(&config.directory) {
        eprintln!(
            "[CACHE] cannot create {}: {}; continuing without cache",
            config.directory.display(),
            err
        );
        return;
    }
    let final_path = config.directory.join(format!("{}.xezbc", key));
    let stage =
        match compiler::temp_build_dir::TempBuildDir::new(&config.directory, ".xezim-design") {
            Ok(stage) => stage,
            Err(err) => {
                eprintln!("[CACHE] cannot stage {}: {}", final_path.display(), err);
                return;
            }
        };
    let temp_path = stage.path().join("design.xezbc");
    // Cache hits repopulate `source_texts` and `source_line_maps` from the
    // preprocess pass; omit them from the cache artifact to keep it compact.
    let saved_texts = std::mem::take(&mut elab.source_texts);
    let saved_maps = std::mem::take(&mut elab.source_line_maps);
    let write_res = write_compiled(elab, temp_path.to_string_lossy().as_ref());
    elab.source_texts = saved_texts;
    elab.source_line_maps = saved_maps;
    if let Err(err) = write_res {
        eprintln!("[CACHE] cannot write {}: {}", temp_path.display(), err);
        return;
    }
    if let Err(err) = std::fs::rename(&temp_path, &final_path) {
        // A concurrent process may have populated the same content key first.
        if !final_path.is_file() {
            eprintln!("[CACHE] cannot publish {}: {}", final_path.display(), err);
        }
        return;
    }
    chatter!("[CACHE] stored {} ({})", key, final_path.display());
}

#[cfg(test)]
mod design_cache_tests {
    use super::*;

    fn key(config: &DesignCacheConfig, source: &str, top: Option<&str>) -> String {
        design_cache_key(
            config,
            &[source.to_string()],
            &["design.sv".to_string()],
            top,
            &["include".to_string()],
            &[("FEATURE".to_string(), Some("1".to_string()))],
            None,
        )
        .0
    }

    #[test]
    fn design_cache_key_is_stable_and_tracks_semantics() {
        let base = DesignCacheConfig {
            directory: std::path::PathBuf::from("unused"),
            semantic_salt: "sv2023=true;strict=true".to_string(),
            dependency_files: Vec::new(),
        };
        assert_eq!(
            key(&base, "module top; endmodule", Some("top")),
            key(&base, "module top; endmodule", Some("top"))
        );
        assert_ne!(
            key(&base, "module top; endmodule", Some("top")),
            key(&base, "module top; wire x; endmodule", Some("top"))
        );
        assert_ne!(
            key(&base, "module top; endmodule", Some("top")),
            key(&base, "module top; endmodule", Some("other"))
        );

        let mut different_mode = base.clone();
        different_mode.semantic_salt = "sv2023=false;strict=true".to_string();
        assert_ne!(
            key(&base, "module top; endmodule", Some("top")),
            key(&different_mode, "module top; endmodule", Some("top"))
        );
    }

    #[test]
    fn design_cache_key_tracks_library_contents() {
        let unique = format!(
            "xezim-cache-key-{}-{:?}.sv",
            std::process::id(),
            std::thread::current().id()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::write(&path, "module cell; endmodule\n").unwrap();
        let config = DesignCacheConfig {
            directory: std::path::PathBuf::from("unused"),
            semantic_salt: String::new(),
            dependency_files: vec![path.clone()],
        };
        let before = key(&config, "module top; endmodule", Some("top"));
        std::fs::write(&path, "module cell; wire changed; endmodule\n").unwrap();
        let after = key(&config, "module top; endmodule", Some("top"));
        let _ = std::fs::remove_file(path);
        assert_ne!(before, after);
    }

    #[test]
    fn design_cache_key_tracks_primary_macros_used_only_in_libraries() {
        let dir = std::env::temp_dir().join(format!("xezim-library-header-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let header = dir.join("settings.svh");
        let lib = dir.join("leaf.sv");
        std::fs::write(&lib, "module leaf; localparam N = `SIZE(1); endmodule\n").unwrap();
        let sources = vec!["`include \"settings.svh\"\nmodule top; leaf u(); endmodule".to_string()];
        let paths = vec![dir.join("top.sv").display().to_string()];
        let config = DesignCacheConfig {
            directory: dir.clone(),
            semantic_salt: String::new(),
            dependency_files: vec![lib],
        };
        // With `--carry-src-macros` the library sees the header's macro; by
        // default it does not, and the key does not follow the header.
        use xezim_core::LibraryMacroCarry as Carry;
        let keys = || {
            let pre = xezim_core::preprocess_design(&sources, &paths, &[], &[]);
            [Carry::Source, Carry::None].map(|carry| {
                [None, Some(&pre)].map(|prepared| {
                    design_cache_key_for(
                        &config,
                        &sources,
                        &paths,
                        Some("top"),
                        &[],
                        &[],
                        prepared,
                        carry,
                    )
                    .0
                })
            })
        };
        std::fs::write(&header, "`define SIZE(x) ((x) + 4)\n").unwrap();
        let [before, before_none] = keys();
        std::fs::write(&header, "`define SIZE(x) ((x) + 8)\n").unwrap();
        let [after, after_none] = keys();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(before[0], before[1]);
        assert_eq!(after[0], after[1]);
        assert_ne!(before[0], after[0]);
        assert_eq!(before_none, after_none);
        assert_ne!(before_none[0], before[0]);
    }

    #[test]
    fn design_cache_key_tracks_included_contents() {
        let unique = format!(
            "xezim-cache-include-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        let header = dir.join("defs.svh");
        std::fs::write(&header, "`define WIDTH 8\n").unwrap();
        let source = "`include \"defs.svh\"\nmodule top; logic [`WIDTH-1:0] x; endmodule\n";
        let config = DesignCacheConfig {
            directory: std::path::PathBuf::from("unused"),
            semantic_salt: String::new(),
            dependency_files: Vec::new(),
        };
        let source_path = dir.join("design.sv").to_string_lossy().into_owned();
        let include_dir = dir.to_string_lossy().into_owned();
        let before = design_cache_key(
            &config,
            &[source.to_string()],
            &[source_path.clone()],
            Some("top"),
            &[include_dir.clone()],
            &[],
            None,
        );
        std::fs::write(&header, "`define WIDTH 16\n").unwrap();
        let after = design_cache_key(
            &config,
            &[source.to_string()],
            &[source_path],
            Some("top"),
            &[include_dir],
            &[],
            None,
        );
        let _ = std::fs::remove_dir_all(dir);
        assert_ne!((before.0, before.1), (after.0, after.1));
    }
}

// ---------------------------------------------------------------------------
// Static variable initializers that call simulation-time system functions
// (issue #26).
//
// IEEE 1800-2017 §6.21 / §10.5: a static variable's initializer is evaluated
// once at simulation start, as if the assignment were made from an `initial`
// block — so it may legally call system functions such as $urandom_range,
// $sformatf("%m"), $test$plusargs or $sqrt whose results only exist at run
// time.
//
// xezim-core's elaboration classifies ANY system call with constant arguments
// as a constant expression (so the §13.4.3 elaboration constants — $clog2,
// $bits, … — still fold in generate conditions and widths), but its
// const-eval implements only that elaboration-constant subset; every other
// system function silently folds to 0/"" and the initializer expression is
// then discarded. Rather than change core's classification, re-scan the
// parsed AST here and re-issue those initializers as synthetic time-0
// assignments in `static_init_blocks`, which the simulator schedules ahead of
// every user `initial` block — giving them the runtime evaluation §6.21
// requires.

/// System functions xezim-core's elaboration const-eval genuinely implements
/// (see `eval_const_expr_val` in xezim-core/src/elaborate.rs). Initializers
/// whose only calls are these keep their elaboration-time folded value.
const ELAB_CONST_SYSFUNCS: &[&str] = &[
    "$clog2",
    "$bits",
    "$unsigned",
    "$signed",
    "$countones",
    "$onehot",
    "$onehot0",
    "$isunknown",
    "$countbits",
    "$size",
    "$left",
    "$right",
    "$high",
    "$low",
    "$dimensions",
];

/// Does the expression contain a system call that elaboration-time const-eval
/// cannot actually evaluate (i.e. one that needs simulation-time state)?
fn contains_simtime_syscall(e: &ast::expr::Expression) -> bool {
    let mut found = false;
    type_lint::visit_expr(e, &mut |e| {
        if let ast::expr::ExprKind::SystemCall(bx_system_call) = &e.kind
            && !ELAB_CONST_SYSFUNCS.contains(&bx_system_call.name.as_str())
            && !matches!(
                bx_system_call.name.as_str(),
                "$__xz_named_cast" | "$__xz_type_cast" | "$__xz_size_cast"
            )
        {let _name = &bx_system_call.name;
            found = true;
        }
    });
    found
}

/// Mirror of xezim-core's `is_const_expr` classification (elaborate.rs,
/// read-only there): true iff elaboration treated `e` as a constant and
/// FOLDED it (discarding the expression). Initializers classified non-const
/// already get a synthetic initial-block assignment from elaboration, so
/// re-issuing those here would run their side effects twice.
fn elab_classifies_const(
    e: &ast::expr::Expression,
    elab: &elaborate::ElaboratedModule,
    scope: &str,
) -> bool {
    use ast::expr::ExprKind;
    // Child-instance parameters are merged into the top table under their
    // instance path ("u1.P"), so check both the bare and scoped names.
    let has_param = |n: &str| -> bool {
        elab.parameters.contains_key(n)
            || (!scope.is_empty() && elab.parameters.contains_key(&format!("{}.{}", scope, n)))
    };
    match &e.kind {
        ExprKind::Number(_) | ExprKind::StringLiteral(_) => true,
        ExprKind::Ident(hier) => {
            let last = hier.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            let base = hier
                .path
                .first()
                .map(|s| s.name.name.as_str())
                .unwrap_or("");
            has_param(last) || (hier.path.len() > 1 && has_param(base))
        }
        ExprKind::Unary { operand, .. } => elab_classifies_const(operand, elab, scope),
        ExprKind::Binary { left, right, .. } => {
            elab_classifies_const(left, elab, scope) && elab_classifies_const(right, elab, scope)
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            elab_classifies_const(condition, elab, scope)
                && elab_classifies_const(then_expr, elab, scope)
                && elab_classifies_const(else_expr, elab, scope)
        }
        ExprKind::Concatenation(parts) => {
            parts.iter().all(|p| elab_classifies_const(p, elab, scope))
        }
        ExprKind::Paren(inner) => elab_classifies_const(inner, elab, scope),
        ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
            elab_classifies_const(expr, elab, scope) || has_param(&member.name)
        }
        ExprKind::Index { expr, index } => {
            elab_classifies_const(expr, elab, scope) && elab_classifies_const(index, elab, scope)
        }
        ExprKind::SystemCall(bx_system_call1) => {let args = &bx_system_call1.args;
            args.iter().all(|a| elab_classifies_const(a, elab, scope))
        }
        _ => false,
    }
}

fn make_bare_ident(name: &str, span: ast::Span) -> ast::expr::Expression {
    use ast::expr::{ExprKind, Expression, HierPathSegment, HierarchicalIdentifier};
    Expression::new(
        ExprKind::Ident(Box::new(HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path: vec![HierPathSegment {
                name: ast::Identifier {
                    name: name.to_string(),
                    span,
                },
                selects: Vec::new(),
                scoped: false,
            }],
            span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })),
        span,
    )
}

/// Bare (single-segment, unselected) identifiers an expression READS.
/// Hierarchical references (`u.x`, `pkg.y`) are deliberately not collected:
/// they name another scope, and a declaration pulled in because of one would
/// have its initializer run a second time for no benefit.
fn collect_bare_reads(e: &ast::expr::Expression, out: &mut Vec<String>) {
    type_lint::visit_expr(e, &mut |e| {
        if let ast::expr::ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
        {
            out.push(h.path[0].name.name.clone());
        }
    });
}

/// This scope's declarators that could be re-issued, in declaration order,
/// skipping unpacked-array declarators (elaboration's assignment-pattern path
/// makes those always procedural).  A `generate` region shares the enclosing
/// scope, so its declarations are collected too.
fn collect_static_init_candidates<'a>(
    items: &'a [ast::decl::ModuleItem],
    out: &mut Vec<(&'a ast::stmt::VarDeclarator, &'a ast::expr::Expression)>,
    depth: u32,
) {
    use ast::decl::ModuleItem;
    if depth > 64 {
        return;
    }
    for item in items {
        if let ModuleItem::DataDeclaration(dd) = item {
            for d in &dd.declarators {
                if !d.dimensions.is_empty() {
                    continue;
                }
                if let Some(init) = &d.init {
                    out.push((d, init));
                }
            }
        } else if let ModuleItem::GenerateRegion(gr) = item {
            collect_static_init_candidates(&gr.items, out, depth + 1);
        }
    }
}

fn walk_module_static_inits(
    items: &[ast::decl::ModuleItem],
    elab: &elaborate::ElaboratedModule,
    scope: &str,
    depth: u32,
    out: &mut Vec<elaborate::InitialBlock>,
    replaced: &mut xezim_core::hasher::HashSet<String>,
) {
    use ast::stmt::{Statement, StatementKind};
    if depth > 64 {
        return; // defensive recursion cap
    }
    // Gather the whole scope first (a `generate` region is the same scope):
    // deciding what to re-issue is a property of the scope, not of one item.
    let mut cand: Vec<(&ast::stmt::VarDeclarator, &ast::expr::Expression)> = Vec::new();
    collect_static_init_candidates(items, &mut cand, depth);
    if cand.is_empty() {
        return;
    }
    // Seed: the initializer itself calls a simulation-time system function that
    // elaboration folded to 0/"".
    let is_seed = |init: &ast::expr::Expression| -> bool { contains_simtime_syscall(init) };
    // §6.21 companion: a declaration that merely READS a re-issued declaration
    // was folded while that name still held its placeholder, so it must be
    // re-issued too — after it.  Take the readers to a fixpoint (`t2` reads
    // `t1`, `t3` reads `t2`). Existing runtime assignments are removed when
    // these replacements are installed, so calls still execute exactly once.
    let mut reissue: Vec<String> = cand
        .iter()
        .filter(|(_, init)| is_seed(init))
        .map(|(d, _)| d.name.name.clone())
        .collect();
    if reissue.is_empty() {
        return;
    }
    loop {
        let mut changed = false;
        for (d, init) in &cand {
            if reissue.iter().any(|r| r == &d.name.name) {
                continue;
            }
            let mut reads = Vec::new();
            collect_bare_reads(init, &mut reads);
            if reads.iter().any(|n| reissue.iter().any(|r| r == n)) {
                reissue.push(d.name.name.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (d, init) in &cand {
        if !elab_classifies_const(init, elab, scope) && !reissue.iter().any(|r| r == &d.name.name) {
            reissue.push(d.name.name.clone());
        }
    }
    // §23.8: an instance's initializer calls its own subroutine. A bare
    // callee can otherwise hit another instance's unqualified function alias.
    fn scope_calls(
        items: &[ast::decl::ModuleItem],
        scope: &str,
        depth: u32,
        bindings: &mut xezim_core::hasher::HashMap<String, ast::expr::Expression>,
    ) {
        use ast::decl::ModuleItem;
        if depth > 64 {
            return;
        }
        for item in items {
            let name = match item {
                ModuleItem::FunctionDeclaration(f)
                    if f.name.scopes.is_empty() && f.name.name.name != "new" =>
                {
                    Some(&f.name.name)
                }
                ModuleItem::TaskDeclaration(t) if t.name.scopes.is_empty() => Some(&t.name.name),
                ModuleItem::GenerateRegion(g) => {
                    scope_calls(&g.items, scope, depth + 1, bindings);
                    None
                }
                _ => None,
            };
            if let Some(name) = name {
                bindings.insert(
                    name.name.clone(),
                    make_bare_ident(&format!("{scope}.{}", name.name), name.span),
                );
            }
        }
    }
    let mut bindings = xezim_core::hasher::HashMap::default();
    if !scope.is_empty() {
        scope_calls(items, scope, 0, &mut bindings);
    }
    let locals = std::collections::HashSet::new();
    let interfaces = xezim_core::hasher::HashMap::default();
    // Emit in DECLARATION order, so every re-issued reader follows the names it
    // reads (the blocks run in this order at time 0).
    for (d, init) in &cand {
        if !is_seed(init) && !reissue.iter().any(|r| r == &d.name.name) {
            continue;
        }
        replaced.insert(if scope.is_empty() {
            d.name.name.clone()
        } else {
            format!("{scope}.{}", d.name.name)
        });
        out.push(elaborate::InitialBlock {
            stmt: Statement::new(
                StatementKind::BlockingAssign {
                    lvalue: make_bare_ident(&d.name.name, d.name.span),
                    rvalue: if bindings.is_empty() {
                        (*init).clone()
                    } else {
                        elaborate::rewrite_expr(init, "", &bindings, &locals, &interfaces)
                    },
                },
                d.name.span,
            ),
            scope: scope.to_string(),
        });
    }
}

/// Re-issue module/interface-scope static variable initializers that call
/// simulation-time system functions (which elaboration const-folded to
/// 0/"") as time-0 `static_init_blocks` assignments — IEEE 1800-2017 §6.21.
pub fn defer_static_syscall_inits(
    defs: &xezim_core::hasher::HashMap<String, SourceDefinition>,
    elab: &mut elaborate::ElaboratedModule,
) {
    let mut out: Vec<elaborate::InitialBlock> = Vec::new();
    let mut replaced = xezim_core::hasher::HashSet::default();
    // The top module/interface/program is not listed in `elab.instances`
    // (instance paths are relative to it), so walk it separately at "".
    if let Some(top) = defs.get(&elab.name) {
        let top_items = match top {
            SourceDefinition::Module(m) => Some(&m.items),
            SourceDefinition::Interface(i) => Some(&i.items),
            SourceDefinition::Program(p) => Some(&p.items),
            _ => None,
        };
        if let Some(items) = top_items {
            walk_module_static_inits(items, elab, "", 0, &mut out, &mut replaced);
        }
    }
    // §6.21 / §23.11 / §24 / §26.5: walk every ELABORATED instance rather than
    // the AST instantiation tree. `ElabInstance::path` is exactly the scope
    // `%m` needs, so this reaches what an AST walk cannot:
    //   * instances inside `generate for` / `generate if` bodies (`g[0].u`) —
    //     the AST has no trip count or taken branch without redoing
    //     elaboration, and inactive branches must NOT be emitted;
    //   * instance-array elements (`u[0]`, `u[1]`), which the AST walk skipped
    //     whenever `inst.dimensions` was nonempty;
    //   * `bind`-inserted instances (§23.11) and everything below them — a bind
    //     is not an AST item in its host, so an AST walk never sees them;
    //   * `program` instances (§24), which are not `SourceDefinition::Module`.
    for inst in &elab.instances {
        let items = match defs.get(inst.def_name.as_str()) {
            Some(SourceDefinition::Module(m)) => &m.items,
            Some(SourceDefinition::Interface(i)) => &i.items,
            Some(SourceDefinition::Program(p)) => &p.items,
            _ => continue,
        };
        walk_module_static_inits(items, elab, &inst.path, 0, &mut out, &mut replaced);
    }
    // Package-scope variables too (`string n = $sformatf("%m.notifier")` in
    // UVM's polling package). The assignment runs inside a block named with
    // the package as its absolute `%m` root, so `%m` reads `pkg`.
    let mut pkgs: Vec<&std::rc::Rc<ast::module::PackageDeclaration>> = defs
        .values()
        .filter_map(|d| match d {
            SourceDefinition::Package(p) => Some(p),
            _ => None,
        })
        .collect();
    pkgs.sort_by(|a, b| a.name.name.cmp(&b.name.name));
    // Match the runtime's package storage: unique exports use the bare
    // cell; only contested names get a separate qualified signal (§26.3).
    let mut owners: xezim_core::hasher::HashMap<&str, usize> = Default::default();
    for name in elab.pkg_var_decls.keys() {
        if let Some((_, leaf)) = name.split_once("::") {
            *owners.entry(leaf).or_default() += 1;
        }
    }
    let contested: xezim_core::hasher::HashSet<&str> = owners
        .into_iter()
        .filter(|(name, count)| {
            *count >= 2
                || elab.wildcard_shadowed.contains(*name)
                || elab.foreign_displaced.contains(*name)
        })
        .map(|(name, _)| name)
        .collect();
    let mut package_out = Vec::new();
    for p in pkgs {
        let items: Vec<_> = p
            .items
            .iter()
            .filter_map(|i| {
                if let ast::decl::PackageItem::Data(d) = i {
                    Some(ast::decl::ModuleItem::DataDeclaration(d.clone()))
                } else {
                    None
                }
            })
            .collect();
        let mut blocks = Vec::new();
        let mut names = xezim_core::hasher::HashSet::default();
        walk_module_static_inits(&items, elab, "", 0, &mut blocks, &mut names);
        for name in names {
            replaced.insert(format!("{}::{name}", p.name.name));
        }
        let mut bindings = xezim_core::hasher::HashMap::default();
        let qualify = |name: &ast::Identifier| {
            ast::expr::Expression::new(
                ast::expr::ExprKind::MemberAccess(Box::new(ast::expr::MemberAccessData {
                    expr: Box::new(make_bare_ident(&p.name.name, name.span)),
                    member: name.clone(),
                    scoped: false,
                })),
                name.span,
            )
        };
        for item in &p.items {
            match item {
                ast::decl::PackageItem::Data(d) => {
                    for decl in &d.declarators {
                        let storage = if contested.contains(decl.name.name.as_str()) {
                            format!("{}::{}", p.name.name, decl.name.name)
                        } else {
                            decl.name.name.clone()
                        };
                        bindings.insert(
                            decl.name.name.clone(),
                            make_bare_ident(&storage, decl.name.span),
                        );
                    }
                }
                ast::decl::PackageItem::Function(f)
                    if f.name.scopes.is_empty() && f.name.name.name != "new" =>
                {
                    bindings.insert(f.name.name.name.clone(), qualify(&f.name.name));
                }
                ast::decl::PackageItem::Task(t) if t.name.scopes.is_empty() => {
                    bindings.insert(t.name.name.name.clone(), qualify(&t.name.name));
                }
                _ => {}
            }
        }
        for mut block in blocks {
            use ast::stmt::{Statement, StatementKind};
            if let StatementKind::BlockingAssign { lvalue, rvalue } = &mut block.stmt.kind {
                let locals = std::collections::HashSet::new();
                let interfaces = xezim_core::hasher::HashMap::default();
                *lvalue = elaborate::rewrite_expr(lvalue, "", &bindings, &locals, &interfaces);
                *rvalue = elaborate::rewrite_expr(rvalue, "", &bindings, &locals, &interfaces);
            }
            let span = block.stmt.span;
            let scoped = Statement::new(
                StatementKind::SeqBlock {
                    name: Some(ast::Identifier {
                        name: format!("{}{}", compiler::simulator::M_ROOT_MARK, p.name.name),
                        span,
                    }),
                    stmts: vec![block.stmt].into(),
                },
                span,
            );
            // Static scheduling unwraps the outer block; retain the named one.
            block.stmt = Statement::new(
                StatementKind::SeqBlock {
                    name: None,
                    stmts: vec![scoped].into(),
                },
                span,
            );
            package_out.push(block);
        }
    }
    package_out.append(&mut out);
    out = package_out;
    // §6.21: replace an already scheduled initializer, rather than running
    // it again. Preserve unrelated statements in shared initialization blocks.
    fn remove_replaced(
        stmt: &mut ast::stmt::Statement,
        scope: &str,
        replaced: &xezim_core::hasher::HashSet<String>,
    ) -> bool {
        use ast::{expr::ExprKind, stmt::StatementKind};
        match &mut stmt.kind {
            StatementKind::BlockingAssign { lvalue, .. } => {
                if let ExprKind::Ident(h) = &lvalue.kind {
                    let name = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    return !replaced.contains(&name)
                        && (scope.is_empty() || !replaced.contains(&format!("{scope}.{name}")));
                }
                true
            }
            StatementKind::SeqBlock { stmts, .. } => {
                stmts.retain_mut(|s| remove_replaced(s, scope, replaced));
                !stmts.is_empty()
            }
            _ => true,
        }
    }
    // Package initializer indices refer to the old list. Retain their owner
    // identity while pruning/reordering; a module homonym is a different target.
    let package_inits: xezim_core::hasher::HashMap<usize, String> =
        elab.pkg_var_init_blocks.drain(..).collect();
    for (idx, mut block) in std::mem::take(&mut elab.static_init_blocks)
        .into_iter()
        .enumerate()
    {
        let keep = if let Some(owner) = package_inits.get(&idx) {
            !replaced.contains(owner)
        } else {
            remove_replaced(&mut block.stmt, &block.scope, &replaced)
        };
        if keep {
            if let Some(owner) = package_inits.get(&idx) {
                elab.pkg_var_init_blocks.push((out.len(), owner.clone()));
            }
            out.push(block);
        }
    }
    elab.static_init_blocks = out;
}

/// IEEE 1800-2017 §18.5.1 — re-install out-of-class constraint bodies
/// (`constraint ClassName::name { … }`) that elaboration lost.
///
/// Elaboration DOES install those bodies into the class's constraint
/// prototype, but `inline_instantiations` afterwards repopulates the class
/// table from the raw AST (`elab.classes.insert(name, elaborate_class(c))`),
/// and the AST `ClassDeclaration` carries only the empty `constraint c;`
/// prototype — so the body is dropped again and the constraint never reaches
/// the solver (an `unique_a inside {[1:10]}` written out-of-class simply did
/// not constrain anything).
///
/// The bodies only exist in the parsed descriptions, which elaboration
/// consumes, so recover them by re-parsing. Gated on the design actually
/// having an out-of-class constraint whose class-side prototype is still
/// body-less, so the common case pays nothing.
fn reinstall_ooc_constraint_bodies(
    sources: &[String],
    source_paths: &[String],
    include_dirs: &[String],
    defines: &[(String, Option<String>)],
    elab: &mut elaborate::ElaboratedModule,
) {
    let needed: Vec<(String, String)> = elab
        .out_of_class_constraints
        .iter()
        .filter(|(cn, nn)| {
            elab.classes
                .get(cn)
                .and_then(|cd| cd.constraints.get(nn))
                .is_some_and(|c| c.items.is_empty())
        })
        .cloned()
        .collect();
    if needed.is_empty() {
        return;
    }
    let mut pp = preprocessor::Preprocessor::new();
    for dir in include_dirs {
        pp.add_include_dir(std::path::PathBuf::from(dir));
    }
    for (name, val) in defines {
        pp.define_command_line(
            name.clone(),
            preprocessor::MacroDef {
                name: name.clone(),
                params: None,
                body: val.clone().unwrap_or_default(),
            },
        );
    }
    for (i, source) in sources.iter().enumerate() {
        let path = source_paths.get(i).map(std::path::PathBuf::from);
        let pre = pp.preprocess_file(source, path.as_deref());
        let tokens =
            lexer::Lexer::new_for_file(&pre, source_paths.get(i).map(String::as_str)).tokenize();
        let mut parser = sv_parser::parse::Parser::new(tokens);
        let src_ast = parser.parse_source_text();
        drop(parser);
        for d in &src_ast.descriptions {
            let ast::Description::OutOfClassConstraint {
                class_name,
                constraint_name,
                items,
            } = d
            else {
                continue;
            };
            if items.is_empty()
                || !needed
                    .iter()
                    .any(|(cn, nn)| cn == class_name && nn == constraint_name)
            {
                continue;
            }
            if let Some(cd) = elab
                .classes
                .get_mut(class_name)
                .map(std::sync::Arc::make_mut)
            {
                if let Some(con) = std::sync::Arc::make_mut(&mut cd.constraints).get_mut(constraint_name) {
                    // The prototype may be shared with other copies of the
                    // class; the body belongs to this one.
                    let con = std::sync::Arc::make_mut(con);
                    con.items = items.clone();
                    con.has_body = true;
                }
            }
        }
    }
}

/// The encoded size of a value in the artifact format, for the memory
/// diagnostics: counted through a sink, never buffered.
pub(crate) fn serialized_len<T: serde::Serialize>(v: &T) -> usize {
    bincode::serde::encode_into_std_write(v, &mut std::io::sink(), xezim_core::xez_bincode_config())
        .unwrap_or(0)
}

/// `XEZIM_MEM_CENSUS`: the elaborated design as elaboration hands it over —
/// serialized size per field (a stand-in for heap size that ranks them) and
/// the sizes of the AST node types that make up most of it.
///
/// Emits only internal table names, counts, and byte sizes — no proprietary
/// source paths, module names, or signal identifiers.
pub fn print_elab_census(elab: &elaborate::ElaboratedModule) {
    elab_census(elab);
}

fn elab_census(elab: &elaborate::ElaboratedModule) {
    fn ser<T: serde::Serialize>(v: &T) -> usize {
        serialized_len(v)
    }
    let mut rows: Vec<(&str, usize)> = vec![
        ("signals", ser(&elab.signals)),
        ("always_blocks", ser(&elab.always_blocks)),
        ("initial_blocks", ser(&elab.initial_blocks)),
        ("continuous_assigns", ser(&elab.continuous_assigns)),
        ("functions", ser(&elab.functions)),
        ("tasks", ser(&elab.tasks)),
        ("classes", ser(&elab.classes)),
        ("var_decl_types", ser(&elab.var_decl_types)),
        ("typedef_types", ser(&elab.typedef_types)),
        ("parameters", ser(&elab.parameters)),
        ("instances", ser(&elab.instances)),
        ("nets", ser(&elab.nets)),
        ("vector_nets", ser(&elab.vector_nets)),
        ("resolved_net_kinds", ser(&elab.resolved_net_kinds)),
        ("port_aliases", ser(&elab.port_aliases)),
        ("input_port_actuals", ser(&elab.input_port_actuals)),
        ("decl_sites", ser(&elab.decl_sites)),
        ("source_texts", ser(&elab.source_texts)),
        ("arrays", ser(&elab.arrays)),
        ("unpacked_decl_dims", ser(&elab.unpacked_decl_dims)),
        ("packed_full_dims", ser(&elab.packed_full_dims)),
        ("packed_struct_fields", ser(&elab.packed_struct_fields)),
        (
            "packed_signal_elem_widths",
            ser(&elab.packed_signal_elem_widths),
        ),
        ("property_decls", ser(&elab.property_decls)),
        ("property_params", ser(&elab.property_params)),
        ("two_state_signals", ser(&elab.two_state_signals)),
    ];
    rows.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
    eprintln!(
        "[MEM-CENSUS] === elaborated design (serialized MB) — {} signals, {} CA, {} always, {} pending always, {} pending initial, {} pending CA, {} deferred fns, {} deferred tasks ===",
        elab.signals.len(),
        elab.continuous_assigns.len(),
        elab.always_blocks.len(),
        elab.pending_always.len(),
        elab.pending_initial.len(),
        elab.pending_cont_assign.len(),
        elab.deferred_function_bodies.len(),
        elab.deferred_task_bodies.len(),
    );
    for (name, b) in rows.iter().take(16) {
        if *b > 0 {
            eprintln!("[MEM-CENSUS] {:>9.1} MB  {}", *b as f64 / 1048576.0, name);
        }
    }
    use std::mem::size_of;
    eprintln!(
        "[MEM-CENSUS] node sizes: Expression={} ExprKind={} HierarchicalIdentifier={} HierPathSegment={} Identifier={} Statement={} StatementKind={} Span={} ContinuousAssignment={} PendingContAssign={} ElabInstance={} Signal={} Value={}",
        size_of::<ast::expr::Expression>(),
        size_of::<ast::expr::ExprKind>(),
        size_of::<ast::expr::HierarchicalIdentifier>(),
        size_of::<ast::expr::HierPathSegment>(),
        size_of::<ast::Identifier>(),
        size_of::<ast::stmt::Statement>(),
        size_of::<ast::stmt::StatementKind>(),
        size_of::<ast::Span>(),
        size_of::<elaborate::ContinuousAssignment>(),
        size_of::<elaborate::PendingContAssign>(),
        size_of::<elaborate::ElabInstance>(),
        size_of::<elaborate::Signal>(),
        size_of::<xezim_core::Value>(),
    );
}

/// Simulate a single source string.

/// Realtime-clock stopwatch for HUMAN-FACING phase/profile reports.
///
/// `std::time::Instant` is CLOCK_MONOTONIC, and on this project's WSL2 host
/// the monotonic clock drifts several percent FAST of realtime (+7.1%
/// measured directly, 2026-08-25). Instant-based report spans then exceed
/// the process wall `/usr/bin/time` sees — 306.9 s "simulation" against a
/// 302.1 s process on one c906 run — which is impossible for a real duration
/// and corrupts cross-simulator comparisons. `SystemTime` is CLOCK_REALTIME
/// and matches external harnesses. A realtime step (NTP) can only distort a
/// printed report, never simulation semantics: scheduling keeps `Instant`.
#[derive(Clone, Copy)]
pub struct WallTimer(std::time::SystemTime);

impl WallTimer {
    pub fn now() -> Self {
        Self(std::time::SystemTime::now())
    }
    pub fn elapsed(&self) -> std::time::Duration {
        self.0.elapsed().unwrap_or_default()
    }
}

pub fn simulate(source: &str, max_time: u64) -> Result<compiler::Simulator, String> {
    simulate_multi(
        &[source.to_string()],
        max_time,
        None,
        &[],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &[],
        None,
        &[],
        0,
        u64::MAX,
        None,
        &[],
        None,
        None,
        None,
        None,
        false,
    )
}

/// Name of the large-stack worker thread the `xezim` binary runs on. A
/// `simulate_multi` call made on it runs there instead of on a second worker.
pub const CLI_WORKER_THREAD: &str = "xezim-main";

/// The CLI exhausted its worker stack choices and must stay on the current
/// thread. This process-local choice must not alter children's environment.
#[doc(hidden)]
pub static CLI_CURRENT_THREAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Runs compile and simulation on the calling thread. On Unix x86_64 and
/// aarch64, library calls use an alternate stack for deeply recursive
/// designs. XEZIM_STACK_MB sets its reserved size (0 uses the existing stack).
/// The CLI already provides its own stack.
#[allow(clippy::too_many_arguments)]
pub fn simulate_multi(
    sources: &[String],
    max_time: u64,
    top_module_name: Option<&str>,
    include_dirs: &[String],
    source_paths: &[String],
    settle_limit: Option<u32>,
    activity_mon: bool,
    sdf_file: Option<&str>,
    sdf_select: Option<xezim_core::sdf::DelaySelect>,
    defines: &[(String, Option<String>)],
    plusargs: &[String],
    xtrace_file: Option<&str>,
    xtrace_scopes: &[String],
    xtrace_from_ns: u64,
    xtrace_to_ns: u64,
    fst_file: Option<&str>,
    fst_scopes: &[String],
    emit_hypergraph: Option<&str>,
    load_partition: Option<&str>,
    write_profile: Option<&str>,
    profile_input: Option<&str>,
    collapse_islands: bool,
) -> Result<compiler::Simulator, String> {
    let stack_mb: usize = std::env::var("XEZIM_STACK_MB")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1024);
    // The command line already runs on its selected worker
    // (`CLI_WORKER_THREAD`), and calls this with nothing else on it.
    // A second worker reserved the address range
    // again: two 1 GiB stacks are half of a 4 GiB address-space limit, and
    // the allocation that failed first under one was the design's, not a
    // stack's.
    let on_cli_worker = std::thread::current().name() == Some(CLI_WORKER_THREAD);
    let run = || {
        simulate_multi_inner(
            sources,
            max_time,
            top_module_name,
            include_dirs,
            source_paths,
            settle_limit,
            activity_mon,
            sdf_file,
            sdf_select,
            defines,
            plusargs,
            xtrace_file,
            xtrace_scopes,
            xtrace_from_ns,
            xtrace_to_ns,
            fst_file,
            fst_scopes,
            emit_hypergraph,
            load_partition,
            write_profile,
            profile_input,
            collapse_islands,
        )
    };
    if stack_mb == 0
        || on_cli_worker
        || CLI_CURRENT_THREAD.load(std::sync::atomic::Ordering::Relaxed)
    {
        run()
    } else {
        compiler::simulator::run_on_simulation_stack(stack_mb, run)?
    }
}

#[allow(clippy::too_many_arguments)]
fn simulate_multi_inner(
    sources: &[String],
    max_time: u64,
    top_module_name: Option<&str>,
    include_dirs: &[String],
    source_paths: &[String],
    settle_limit: Option<u32>,
    activity_mon: bool,
    sdf_file: Option<&str>,
    sdf_select: Option<xezim_core::sdf::DelaySelect>,
    defines: &[(String, Option<String>)],
    plusargs: &[String],
    xtrace_file: Option<&str>,
    xtrace_scopes: &[String],
    xtrace_from_ns: u64,
    xtrace_to_ns: u64,
    fst_file: Option<&str>,
    fst_scopes: &[String],
    emit_hypergraph: Option<&str>,
    load_partition: Option<&str>,
    write_profile: Option<&str>,
    profile_input: Option<&str>,
    collapse_islands: bool,
) -> Result<compiler::Simulator, String> {
    xezim_core::elaborate::set_vpi_net_drivers(compiler::simulator::foreign_libraries_configured());
    let _oom_trace = xezim_core::oom_trace::session();
    let total_start = WallTimer::now();
    let compilation_start = WallTimer::now();
    rss_trace("start");
    // IEEE 1800-2017 §9.4.5: the parser discards intra-assignment delays
    // (`lhs = #d rhs`); canonicalize them into a marker call the simulator
    // implements (see `intra_delay`) before parsing.
    let raw_sources = sources;
    let rewritten_sources: Option<Vec<String>> = {
        let mut owned: Option<Vec<String>> = None;
        for (idx, s) in raw_sources.iter().enumerate() {
            if let std::borrow::Cow::Owned(rewritten) =
                intra_delay::rewrite_intra_assignment_delays_cow(s)
            {
                let vec = owned.get_or_insert_with(|| raw_sources[..idx].to_vec());
                vec.push(rewritten);
            } else if let Some(vec) = owned.as_mut() {
                vec.push(s.clone());
            }
        }
        owned
    };
    let sources: &[String] = rewritten_sources.as_deref().unwrap_or(raw_sources);
    // The driver's own preprocessing pass (main.rs), reusable when the
    // rewrite above left every source untouched.
    let mut pre = if rewritten_sources.is_none() {
        take_preprocessed(raw_sources, source_paths, include_dirs, defines)
    } else {
        None
    };
    // Power intent can change elaboration through `load_upf` dependencies and
    // `--upf-top`. The design cache key only tracks HDL inputs and options.
    let cache = design_cache_config().filter(|_| !xezim_core::upf::upf_configured());
    if pre.is_none() {
        // One pass serves the cache key, the intra-assignment delay rewrite
        // below and (on a miss) elaboration.
        pre = Some(xezim_core::preprocess_design(
            sources,
            source_paths,
            include_dirs,
            defines,
        ));
    }
    // §9.4.5 / §22.4 (#567): text spliced in by `include or by a macro
    // exists only after preprocessing, so the pre-parse rewrite above never
    // saw a delay written there. Rewrite the preprocessed texts too; the
    // pass keeps every byte of whitespace, so the line maps stay valid, and
    // a delay already rewritten is left alone.
    if let Some(p) = pre.as_mut() {
        for t in p.texts.iter_mut() {
            if let std::borrow::Cow::Owned(rewritten) =
                intra_delay::rewrite_intra_assignment_delays_cow(t)
            {
                *t = rewritten;
            }
        }
    }
    let mut cache_pp_texts: Vec<String> = Vec::new();
    let mut cache_line_maps = Vec::new();
    let cache_key = cache.as_ref().map(|config| {
        let (key, texts, maps) = design_cache_key(
            config,
            sources,
            source_paths,
            top_module_name,
            include_dirs,
            defines,
            pre.as_ref(),
        );
        cache_pp_texts = texts;
        cache_line_maps = maps;
        key
    });
    let cached_elab = cache
        .as_ref()
        .zip(cache_key.as_deref())
        .and_then(|(config, key)| read_design_cache(config, key));

    let elab = if let Some(mut elab) = cached_elab {
        drop(rewritten_sources);
        // The artifact skips the (large) preprocessed texts; refill them from
        // the cache-key pass so runtime diagnostics keep `file:line`
        // resolution on cache hits. `source_files` / `src_file_of_module`
        // travel inside the artifact.
        match pre.take() {
            Some(p) => {
                elab.source_texts = p.texts;
                elab.source_line_maps = p.line_maps;
            }
            None => {
                elab.source_texts = std::mem::take(&mut cache_pp_texts);
                elab.source_line_maps = std::mem::take(&mut cache_line_maps);
            }
        }
        if elab.source_files.is_empty() {
            elab.source_files = source_paths.to_vec();
        }
        // A cache HIT skips elaboration, which is what records the `-v`/`-y`
        // library files it adopted definitions from; restore that record
        // from the artifact so its readers (`--dump-merged-sv`) see the
        // library files a miss would (#1723).
        xezim_core::restore_adopted_libs(&elab.adopted_libs);
        // A cache HIT skips elaboration, so its diagnostics (implicit-net
        // warnings, port-width lint, unresolved-module notes, width-underflow)
        // would silently vanish — replay the ones captured on the cold run.
        for line in &elab.elab_diagnostics {
            eprintln!("{}", line);
        }
        elab
    } else {
        drop(cache_pp_texts);
        drop(cache_line_maps);
        // Capture elaboration diagnostics so a future warm hit can replay them.
        if cache.is_some() {
            xezim_core::elab_diag_capture_begin();
        }
        // Fresh per-kind duplicate counters for this elaboration, so a second
        // run in the same process/thread reports its own first five.
        xezim_core::elab_diag_reset_counts();
        let (definitions, mut elab) = xezim_core::parse_and_elaborate_multi_preprocessed(
            sources,
            top_module_name,
            include_dirs,
            source_paths,
            defines,
            pre.take(),
        )?;
        rss_trace("parse+elaborate");
        let phases = std::env::var_os("XEZIM_COMPILE_PHASES").is_some();
        let mut phase_t = WallTimer::now();
        let mut phase = |label: &str| {
            if phases {
                eprintln!(
                    "[ELAB-PHASE] {}: {:.1}ms",
                    label,
                    phase_t.elapsed().as_secs_f64() * 1000.0
                );
                phase_t = WallTimer::now();
            }
        };
        if std::env::var_os("XEZIM_MEM_CENSUS").is_some() {
            elab_census(&elab);
        }

        // §18.5.1: recover any out-of-class constraint body that the class-table
        // repopulation in `inline_instantiations` dropped.
        reinstall_ooc_constraint_bodies(sources, source_paths, include_dirs, defines, &mut elab);
        // The rewritten source texts are dead from here on (the elaborated
        // design keeps its own preprocessed copies for diagnostics); don't
        // carry a second copy of the whole design through simulation.
        drop(rewritten_sources);

        // Second-pass `should_fail` lint (additive — reuses the elaboration above,
        // no extra cost; does not alter elaborate/simulate behavior). Rejecting
        // here makes `:type: simulation` should_fail tests exit non-zero too, not
        // just the `--compile` path.
        {
            let dv: Vec<&SourceDefinition> = definitions.values().collect();
            let lint = should_fail_lint::lint_should_fail(&dv, &elab);
            if !lint.is_empty() {
                // Keep each message on its own line: `report_fatal_error`
                // judges located-ness per line, so a message that already
                // carries a `file:line:col:` prefix keeps it instead of the
                // whole batch being wrapped as one `Simulation error:`.
                return Err(lint.join("\n"));
            }
        }

        // §6.21: static initializers calling simulation-time system functions
        // were const-folded to garbage by elaboration — re-issue them as time-0
        // static-init assignments before the AST is dropped (issue #26).
        defer_static_syscall_inits(&definitions, &mut elab);
        static_array_bounds::record_static_array_bounds(&definitions, &mut elab);
        phase("constraint bodies, lint, static inits");

        // Drop the parsed AST and scope trees before constructing runtime
        // state, and hand their pages back at once: the allocator would
        // otherwise keep them resident for its purge delay, right while
        // `Simulator::new` makes its largest fresh allocations, and peak RSS
        // would carry both.
        drop(definitions);
        xezim_core::scope_tree::clear();
        xezim_core::release_free_memory();
        rss_trace("parsed AST dropped");
        phase("parsed AST dropped");

        if let Some((config, key)) = cache.as_ref().zip(cache_key.as_deref()) {
            // `ElaboratedModule`'s serializer streams pending bodies directly
            // into the cache artifact without eagerly materializing them in
            // memory, so `Simulator::new` keeps lazy pending drains too (#721).
            // Fold the captured elaboration diagnostics into the artifact so a
            // later warm hit replays them instead of running silent.
            elab.elab_diagnostics = xezim_core::elab_diag_capture_take();
            write_design_cache(config, key, &mut elab);
        }
        elab
    };

    let mut sim = compiler::Simulator::new_for_sdf(elab, max_time, sdf_file.is_some());
    rss_trace("simulator constructed");
    if let Some((config, key)) = cache.as_ref().zip(cache_key.as_deref()) {
        sim.set_prepared_comb_cache_path(Some(config.directory.join(format!("{}.xezcomb", key))));
    }
    if let Some(limit) = settle_limit {
        sim.settle_limit = limit;
    }
    sim.activity_mon = activity_mon;
    sim.xtrace_file = xtrace_file.map(|s| s.to_string());
    sim.xtrace_scopes = xtrace_scopes.to_vec();
    sim.xtrace_from_ns = xtrace_from_ns;
    sim.xtrace_to_ns = xtrace_to_ns;
    sim.fst_file = fst_file.map(|s| s.to_string());
    sim.fst_scopes = fst_scopes.to_vec();
    sim.set_plusargs(plusargs);
    // Default argv for vpi_get_vlog_info — the real CLI passes the
    // full tokenized list via set_args() in main.rs. Here we hand
    // back just "xezim" + plusargs so UVM's tool banner works for
    // library users that never go through the binary.
    let mut argv: Vec<String> = vec!["xezim".to_string()];
    argv.extend(plusargs.iter().cloned());
    sim.set_args(&argv);

    // Stored regardless of --sdf: a runtime `$sdf_annotate` honors the
    // CLI-selected min/typ/max (or the +mindelays/+typdelays/+maxdelays
    // plusargs, which main.rs folds into sdf_select).
    sim.sdf_select = sdf_select;
    if let Some(sdf_path) = sdf_file {
        let sdf_content = std::fs::read_to_string(sdf_path)
            .map_err(|e| format!("Cannot read SDF file '{}': {}", sdf_path, e))?;
        let sdf = xezim_core::sdf::parse_sdf(&sdf_content)
            .map_err(|e| format!("SDF parse error in '{}': {}", sdf_path, e))?;
        drop(sdf_content);
        let select = sdf_select.unwrap_or(xezim_core::sdf::DelaySelect::Typ);
        // SDF values scale to the simulation tick (the finest precision in
        // the design), like every other delay.
        let annotation = sim.resolve_sdf(sdf, select, None);
        sim.sdf_annotation = Some(annotation);
        rss_trace("SDF file read");
    }
    sim.compile();
    sim.sdf_annotation = None;
    rss_trace("compiled");
    // A compile-time failure (e.g. §6.18 illegal non-class to class-handle
    // assignment) aborts before any block is scheduled; surface it as `Err` so
    // library callers see the compile error instead of a bogus run.
    if !sim.compile_errors.is_empty() {
        return Err(sim.compile_errors.join("; "));
    }
    chatter!(
        "[PHASE] compilation: {:.1}ms",
        compilation_start.elapsed().as_secs_f64() * 1000.0
    );
    // Startup-cost measurement: stop once the design is ready to simulate,
    // before any time-0 process runs.
    if std::env::var_os("XEZIM_EXIT_AFTER_COMPILE").is_some() {
        std::process::exit(0);
    }

    if let Some(path) = emit_hypergraph {
        let t = std::time::Instant::now();
        // Phase-2 profile-guided emission: --profile-input takes
        // precedence; falls back to static weights without it.
        let prof = if let Some(pp) = profile_input {
            match compiler::simulator::Phase2Profile::load_from_file(pp) {
                Ok(p) => {
                    eprintln!(
                        "[PART] using profile {} ({} blocks, {} signals)",
                        pp,
                        p.edge_block_exec_ns.len(),
                        p.signal_toggle_count.len()
                    );
                    Some(p)
                }
                Err(e) => {
                    eprintln!(
                        "[PART] failed to load profile {}: {} — falling back to static",
                        pp, e
                    );
                    None
                }
            }
        } else {
            None
        };
        // Phase-3 island analysis (optional). Computes which blocks
        // MUST be co-located across cores (async-reset cones, comb
        // SCCs) and collapses them into super-vertices in the emitted
        // hypergraph. Without --collapse-islands, every block is its
        // own vertex (Phase 1/2 behavior).
        let islands = if collapse_islands {
            Some(sim.compute_phase3_islands())
        } else {
            None
        };
        let result = sim.emit_edge_block_hypergraph_full(path, prof.as_ref(), islands.as_deref());
        match result {
            Ok((nv, ne)) => eprintln!(
                "[PART] hypergraph written to {} ({} vertices, {} hyperedges, weights={}, islands={}) in {:.1}ms",
                path,
                nv,
                ne,
                if prof.is_some() { "profile" } else { "static" },
                if islands.is_some() { "phase3" } else { "off" },
                t.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => eprintln!("[PART] failed to write hypergraph to {}: {}", path, e),
        }
    }
    if let Some(path) = load_partition {
        let t = std::time::Instant::now();
        match sim.load_partition_file(path) {
            Ok((n, parts)) => eprintln!(
                "[PART] loaded partition from {} ({} assignments, k={}) in {:.1}ms",
                path,
                n,
                parts,
                t.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => eprintln!("[PART] failed to load partition from {}: {}", path, e),
        }
    }

    let simulation_start = WallTimer::now();
    sim.simulate();
    rss_trace("simulated");
    if std::env::var_os("XEZIM_MEM_CENSUS").is_some() {
        let (named_widths, width_ranges) = sim.widths.storage_counts();
        eprintln!(
            "[MEM-CENSUS] signal widths: {} logical entries ({} named, {} fixed-array ranges)",
            sim.widths.len(), named_widths, width_ranges
        );
        let named = sim.signals.map_entries().count();
        eprintln!(
            "[MEM-CENSUS] end of run: runtime name->value map {} entries ({} named, {} dense); {}",
            sim.signals.len(),
            named,
            sim.signals.len() - named,
            sim.class_heap_census()
        );
    }
    chatter!(
        "[PHASE] simulation: {:.1}ms",
        simulation_start.elapsed().as_secs_f64() * 1000.0
    );

    if let Some(path) = write_profile {
        let t = std::time::Instant::now();
        match sim.write_phase2_profile(path) {
            Ok(()) => eprintln!(
                "[PART] profile written to {} in {:.1}ms (set XEZIM_EDGE_BLOCK_STATS=1 to populate)",
                path,
                t.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => eprintln!("[PART] failed to write profile to {}: {}", path, e),
        }
    }

    let total_elapsed = total_start.elapsed();
    chatter!(
        "[PHASE] total: {:.1}ms",
        total_elapsed.as_secs_f64() * 1000.0
    );
    chatter!("------------------------------");
    // The result line itself is the CLI's to print, on stdout (main.rs). Printing
    // it here too put it on BOTH streams, so it appeared twice in any terminal
    // or merged log.
    Ok(sim)
}
