//! VHDL designs simulated end to end: each source is checked against its
//! expected output and exit status. Existing reference cases can be
//! regenerated with `designs/regen.sh`; per-case run options and simulator
//! environment settings are read from `.args` and `.env` files.
//!
//! The assertion-driven `pending_*` cases specify expected completion from
//! IEEE 1076. The activity regression fails on the frozen baseline; the
//! other pending-driver regressions also pass on that baseline.

use std::path::PathBuf;
use std::process::Command;

fn designs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vhdl/designs")
}

/// Compares the run of `<name>.vhd` with its reference; returns its stderr.
fn check(name: &str) -> String {
    check_with(name, &[])
}

/// `check` with the simulator settings `env` beside those of `<name>.env`.
fn check_with(name: &str, env: &[(&str, &str)]) -> String {
    let dir = designs();
    // Run in a directory of its own: a design may create files.
    let run_dir = std::env::temp_dir().join(format!(
        "xezim-vhdl-{}-{}-{}",
        name,
        env.len(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&run_dir);
    std::fs::create_dir_all(&run_dir).expect("run directory");
    let src = format!("{}.vhd", name);
    std::fs::copy(dir.join(&src), run_dir.join(&src)).expect("copy design");
    // Run options (GHDL's), if the design has any.
    let opts = std::fs::read_to_string(dir.join(format!("{}.args", name))).unwrap_or_default();
    // Simulator settings (`KEY=VALUE` lines), if the design needs any.
    let settings = std::fs::read_to_string(dir.join(format!("{}.env", name))).unwrap_or_default();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--ena-vhd")
        .current_dir(&run_dir)
        .envs(settings.lines().filter_map(|l| l.split_once('=')))
        .envs(env.iter().copied())
        .arg("--no-cache")
        .args(opts.split_whitespace())
        .arg(&src)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&run_dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let actual: Vec<&str> = stdout
        .lines()
        .filter(|l| {
            !(l.starts_with("=== xezim")
                || l.starts_with("git ")
                || l.starts_with("Simulation finished at time")
                || l.starts_with("[xezim]"))
        })
        .collect();
    let golden = std::fs::read_to_string(dir.join(format!("{}.golden", name))).expect("golden");
    let exit: i32 = std::fs::read_to_string(dir.join(format!("{}.exit", name)))
        .expect("exit status")
        .trim()
        .parse()
        .expect("exit status number");
    assert_eq!(
        actual.join("\n").trim_end(),
        golden.trim_end(),
        "{}.vhd differs from GHDL\nstderr:\n{}",
        name,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(exit), "{}.vhd exit status", name);
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// §10.3 report and §10.4 assertion messages at every severity, GHDL's
/// `@<time>` format, `'image` of integer, real, time, boolean, character
/// and bit (§16.2.2); severity FAILURE stops the run with exit status 1.
#[test]
fn report_formats() {
    check("report_formats");
}

/// The `@<time>` of messages: the largest unit up to ms dividing it.
#[test]
fn time_format() {
    check("time_format");
}

/// Simulation time up to an hour; INTEGER and TIME bounds (§5.2.3, §5.2.4).
#[test]
fn time_units() {
    check("time_units");
}

/// Assertion of severity FAILURE (§10.4).
#[test]
fn assert_failure() {
    check("assert_failure");
}

/// A value outside its subtype: bound check failure (§14.7.3.1).
#[test]
fn bound_check() {
    check("bound_check");
}

/// An array index outside the index range (§8.4).
#[test]
fn index_check() {
    check("index_check");
}

/// INTEGER overflow (§5.2.3.1).
#[test]
fn overflow() {
    check("overflow");
}

/// `std.env.stop` and `std.env.finish` (§16.5).
#[test]
fn env_stop() {
    check("env_stop");
}

#[test]
fn env_finish() {
    check("env_finish");
}

/// A clock from a conditional concurrent assignment with `after`, and a
/// process sensitive to it (§11.6, §10.5.2).
#[test]
fn clock_report() {
    check("clock_report");
}

/// Delta cycles of a chain of concurrent assignments (§14.7.5).
#[test]
fn deltas() {
    check("deltas");
}

/// `wait on`, `wait until`, `wait for` and their combinations (§10.2).
#[test]
fn waits() {
    check("waits");
}

/// Inertial and transport delay, `reject`, waveforms (§10.5.2.2).
#[test]
fn delays() {
    check("delays");
}

/// Signal attributes 'event, 'last_value, 'last_event, 'active, and type
/// attributes (§16.2).
#[test]
fn attributes() {
    check("attrs");
}

/// Overloaded functions, default and named parameters, inout parameters,
/// recursion, a package with a deferred constant (§4).
#[test]
fn subprograms() {
    check("subprograms");
}

/// if, case with ranges, for loops both ways, while, labelled next/exit
/// across nested loops, null ranges (§10.8–§10.12).
#[test]
fn control() {
    check("control");
}

/// Arrays: aggregates, slices, concatenation, equality and ordering,
/// `'range` loops, bit_vector logic (§5.3.2, §9.2, §9.3.3).
#[test]
fn arrays() {
    check("arrays");
}

/// A range choice may give an array the length of the choice (§9.3.3.3):
/// a slice (including a one-element slice), a bit string, a hex string,
/// and the same form for `bit_vector` and an integer array. A scalar
/// choice still repeats the element.
#[test]
fn agg_slice() {
    check("agg_slice");
}

/// An array of the aggregate's type as an element association (§9.3.3.3):
/// positional bit strings and slices, two range choices sharing one
/// value, unconstrained aggregates as long as their elements, integer and
/// string positional arrays before `others`, slices of an array of
/// vectors, and an `(open)(7 downto 0)` element subtype.
#[test]
fn agg_array_value() {
    check("agg_array_value");
}

/// A port of a constrained array subtype whose bounds differ from the
/// actual's is indexed by its own bounds, reading and writing (§6.5.6.3).
#[test]
fn port_formal_bounds() {
    check("port_formal_bounds");
}

/// A signal of a record subtype constraining an array field: the field and
/// a slice of it assigned, a concurrent assignment following (§5.3.3).
#[test]
fn record_constrained_field() {
    check("record_constrained_field");
}

/// Records: aggregates, element selection, a record signal (§5.3.3).
#[test]
fn records() {
    check("records");
}

/// Subtype range check in a loop (§14.7.3.1).
#[test]
fn range_checks() {
    check("checks");
}

/// IEEE.STD_LOGIC_1164 compiled from its source: the logical operators
/// through their two-dimensional tables, conversions, TO_STRING and
/// TO_HSTRING, RESOLVED, the matching operators `?=` (§9.2.3).
#[test]
fn std_logic() {
    check("std_logic");
}

/// An entity instance with ports collapsed onto the actual signals
/// (§14.7.3.4), IEEE `rising_edge` through a signal parameter, drivers of
/// single elements and slices from several processes (§14.7.2), and a
/// user-defined resolution function (§4.6).
#[test]
fn hierarchy() {
    check("hierarchy");
}

/// Generic values per instance: positional and named generic maps,
/// defaults, generic-dependent subtypes, `open` and literal port actuals
/// (§6.5.6, §14.4.2.2).
#[test]
fn generics() {
    check("generics");
}

/// STD.TEXTIO WRITE of the standard types with justification, field width,
/// DIGITS and UNIT, WRITELINE to OUTPUT, SWRITE, JUSTIFY; LINE as an access
/// type: allocators, `.all`, indexing through it, DEALLOCATE (§5.4, §16.4).
#[test]
fn textio_write() {
    check("textio_write");
}

/// Milestone M2: a clocked IEEE.NUMERIC_STD counter instantiated by a
/// testbench with a generic, a resolved tri-state bus of std_logic
/// vectors driven from two instances and a pull, TEXTIO logging and
/// numeric_std arithmetic, ending with std.env.finish.
#[test]
fn counter_tb() {
    check("counter_tb");
}

/// IEEE.NUMERIC_STD division, MOD and REM of UNSIGNED and SIGNED (the
/// DIVMOD procedure's unconstrained `out` parameters take the actuals'
/// bounds, §4.2.2.2).
#[test]
fn numeric_div() {
    check("numeric_div");
}

/// The same with every function compiled on its first call. The division has
/// parameters and variables of static size only, and calls DIVMOD, which
/// slices unconstrained arrays; compiled, it stopped the run with a false
/// "slice direction mismatch".
#[test]
fn numeric_div_at_first_call() {
    check_with("numeric_div", &[("XEZIM_METHOD_TIER", "0")]);
}

/// A non-static slice inside a scalar function (§8.5), with the function
/// compiled on its first call (`.env`). The slice is an unpacked struct with
/// a dynamic array; a compiled call passing it as flat bits gave the callee
/// an empty array and a slice direction mismatch (#884).
#[test]
fn slice_in_hot_fn() {
    check("slice_in_hot_fn");
}

/// Elements of resolved array signals driven by processes of their own,
/// one element with two sources, SHIFT_LEFT, XOR and a loop in a clocked
/// process (§14.7.3.2): the update copies each driver's elements when the
/// sources share no leaf (xezim-core #155).
#[test]
fn element_drivers() {
    check("element_drivers");
}

/// Whole-vector and element assignments to the fields of a record signal
/// in one cycle, the later one winning (§10.5.2.2), with a delayed
/// transaction between them; `(others => x)` aggregates (§9.3.3.3)
/// (xezim-core #155).
#[test]
fn record_vector_drivers() {
    check("record_vector_drivers");
}

/// SHIFT_LEFT and SHIFT_RIGHT of numeric_std and numeric_bit for UNSIGNED
/// and SIGNED, counts past the length and metavalues (§16.8.5), computed
/// natively.
#[test]
fn numeric_shift() {
    check("numeric_shift");
}

/// An element of an unconstrained three-dimensional formal and of a record
/// field constrained by its signal (§5.3.2.2, §8.4); `front_end.rs` checks
/// that the element's prefix is evaluated once.
#[test]
fn multidim_formal_index() {
    check("multidim_formal_index");
}

/// A signal of an array of unconstrained arrays constrained by its
/// declaration (§5.3.2.2): its elements are stored as structs, and the
/// drivers of its parts and its `'EVENT` tests must use them that way.
#[test]
fn elem_constraint_signal() {
    check("elem_constraint_signal");
}

/// Sensitivity to one element of a nested array of records: a concurrent
/// assignment's implicit list, `wait on` and 'STABLE (§11.3, §10.2,
/// §16.2.4). Reading the element needs a temporary, which belongs to the
/// kernel's test (xezim-core #147).
#[test]
fn sens_nested_record() {
    check("sens_nested_record");
}

/// For-, if-/elsif-/else- and case-generate statements (§11.8): one block
/// per iteration with its own signals, processes and instances, elaborated
/// depth-first in iteration order (§14.5.3).
#[test]
fn generates() {
    check("generates");
}

/// A block statement with generics, generic map, ports and port map
/// (§11.2, §14.5.2) holding a for-generate with declarations and a nested
/// if-generate; signals and subprograms of the enclosing scopes.
#[test]
fn blocks() {
    check("blocks");
}

/// Component declarations and instantiation (§6.8, §11.7.2): default
/// binding to the entity of the same name, configuration specifications by
/// label and `others` with generic and port maps naming the local generics
/// (§7.3), an unbound component, and instantiation of a configuration.
#[test]
fn components() {
    check("components");
}

/// A configuration declaration as the top (§3.4): block configurations of
/// an architecture, of generate iterations by index and range and of an
/// if-generate, component configurations with nested block configurations.
#[test]
fn config_decl() {
    check("config_decl");
}

/// Port associations (§6.5.7.1): conversion functions and type conversions
/// of actuals, formal conversions of out ports, partial association of
/// formals in both directions, a resolved inout bus and a buffer port; no
/// delta is added (§14.7.3.4).
#[test]
fn port_maps() {
    check("port_maps");
}

/// A non-static actual expression is assigned to an implicit signal by an
/// implicit process, one delta behind (§6.5.6.3), unlike a signal name or
/// a conversion function.
#[test]
fn port_exprs() {
    check("port_exprs");
}

/// A generic-width ripple-carry adder of full-adder components in a
/// for-generate with if-generate alternatives, bound by a configuration to
/// two architectures and checked against IEEE.NUMERIC_STD addition.
#[test]
fn ripple_adder() {
    check("ripple_adder");
}

/// Projected waveforms (§10.5.2.2): inertial rejection of several pending
/// transactions keeping the run of the new value, `reject 0 ns`, transport
/// deleting later transactions, and zero-delay elements.
#[test]
fn waveforms() {
    check("waveforms");
}

/// Implicit signals S'STABLE(T), S'QUIET(T), S'DELAYED(T), S'TRANSACTION
/// of signals and elements (§16.2.4) as sensitivities, in a wait condition
/// and in concurrent assignments; 'LAST_ACTIVE.
#[test]
fn implicit_signals() {
    check("implicit_signals");
}

/// Implicit signals are updated in the cycle of their prefix's event or
/// activity (§14.7.5.3 c); 'DELAYED with no time is one delta later.
#[test]
fn implicit_deltas() {
    check("implicit_deltas");
}

/// Postponed processes, a postponed assertion and a postponed procedure
/// call run at the end of a time step with its final values, and last at
/// initialization (§11.3, §14.7.5.2, §14.7.5.3).
#[test]
fn postponed_procs() {
    check("postponed_procs");
}

/// A postponed process causing a delta cycle is an error (§11.3).
#[test]
fn postponed_delta() {
    check("postponed_delta");
}

/// Guarded blocks and assignments (§11.2, §11.6) with nested guards,
/// guarded signals of kinds bus and register (§6.4.2.3), disconnection
/// specifications (§7.4) and drivers turned off by null transactions
/// (§14.7.3.2).
#[test]
fn guarded_blocks() {
    check("guarded_blocks");
}

/// Procedures that wait and assign signals through signal parameters of
/// modes in, out and inout and elements of signals (§4.2.2.3, §10.2), in
/// a package and in a process.
#[test]
fn procedure_waits() {
    check("procedure_waits");
}

/// 'DRIVING and 'DRIVING_VALUE of a signal and an out port (§16.2.4).
#[test]
fn driving_values() {
    check("driving_values");
}

/// Matching case statements and selected assignments (§10.9, §10.5.4)
/// with '-' choices, and the matching operators (§9.2.3).
#[test]
fn matching_case() {
    check("matching_case");
}

/// Record fields wider than 32 bits, and narrower ones beside them, of a
/// variable (§10.6.2) and of a signal (§10.5.2), assigned from a clocked
/// process and from a procedure.
#[test]
fn wide_record_fields() {
    check("wide_record_fields");
}

/// Force and release of signals (§10.5.2.1): the forced value holds from
/// the next cycle whatever the drivers do, until released.
#[test]
fn force_release() {
    check("force_release");
}

/// Generic packages instantiated as a library unit and in an architecture
/// (§4.9, §6.5.6), with a generic type, constants and a function.
#[test]
fn generic_packages() {
    check("generic_packages");
}

/// Generic types of an entity (§6.5.3) bound to INTEGER, REAL and a
/// record, with out-port defaults as initial driving values (§14.7.2).
#[test]
fn generic_types() {
    check("generic_types");
}

/// Generic subprograms instantiated in a package and an architecture
/// (§4.2.1, §4.4), with a generic subprogram formal; the golden is written
/// by hand (GHDL 4.1 cannot call instantiated generic subprograms).
#[test]
fn generic_subprograms() {
    check("generic_subprograms");
}

/// External names (§8.7): absolute and relative paths to signals and
/// constants of instances and blocks.
#[test]
fn external_names() {
    check("external_names");
}

/// Records with unconstrained elements and record constraints (§5.3.3).
#[test]
fn record_constraints() {
    check("record_constraints");
}

/// The IEEE fixed_pkg and float_pkg (§16.10, §16.11), compiled from their
/// sources: fixed-point sizing, resize with saturation and rounding, and
/// float32 arithmetic.
#[test]
fn fixed_float() {
    check("fixed_float");
}

/// Access types (§5.4): an incomplete type for a linked list, allocators,
/// implicit dereference, DEALLOCATE and null.
#[test]
fn access_types() {
    check("access_types");
}

/// Protected types (§5.6) declared in a package and shared between
/// entities and processes, local objects, nested objects, private
/// subprograms and an object passed to a procedure.
#[test]
fn protected_types() {
    check("protected_types");
}

/// Files (§5.5): FILE_OPEN with and without a status, the open kinds,
/// READ/WRITE of scalars, records and arrays (READ with LENGTH), ENDFILE,
/// and GHDL's binary file format.
#[test]
fn file_io() {
    check("file_io");
}

/// A READ of a file that is not open stops the run (§5.5.2).
#[test]
fn file_errors() {
    check("file_errors");
}

/// TEXTIO READ, SREAD, HREAD and OREAD (§16.4) and STD_LOGIC_1164's READ
/// and HREAD, accepting and failing as GHDL does; a failed READ without
/// GOOD stops with GHDL's assertion.
#[test]
fn textio_read() {
    check("textio_read");
}

/// TEXTIO files (§16.4): WRITE variants, HWRITE/OWRITE/BWRITE, TEE,
/// WRITELINE and READLINE of a TEXT file, ENDFILE, READLINE past the end.
#[test]
fn textio_files() {
    check("textio_files");
}

/// Slices and elements as actuals of out/inout parameters (§4.2.2.2).
#[test]
fn slice_actuals() {
    check("slice_actuals");
}

/// Signals of record types driven element by element from several
/// processes (§14.7.2), record elements as port actuals, a resolved
/// element with two drivers, and the event of one element (`rising_edge`
/// of a clock in a record).
#[test]
fn record_signals() {
    check("record_signals");
}

/// The Synopsys packages in library IEEE (GHDL `-fsynopsys`):
/// STD_LOGIC_ARITH, STD_LOGIC_UNSIGNED and STD_LOGIC_MISC, including a
/// loop over `integer range 0 to n - 1` in their bodies.
#[test]
fn synopsys_packages() {
    check("synopsys_packages");
}

/// Actuals of constrained array parameters take the formal's bounds
/// (§4.2.2.1); a length mismatch found at run time is a bound check
/// failure.
#[test]
fn constrained_params() {
    check("constrained_params");
}

/// GHDL's run options `--ieee-asserts=disable-at-0` (the IEEE packages'
/// assertions hidden at time 0) and `--assert-level=error` (an assertion of
/// severity error stops the simulation), from `assert_options.args`.
#[test]
fn assert_options() {
    check("assert_options");
}

/// §16.2.2 'VALUE of scalar types: decimal, based and exponent integer
/// literals, reals, enumeration and character literals, physical literals,
/// blanks ignored; text that is no value fails as in GHDL.
#[test]
fn value_attr() {
    check("value_attr");
}

/// §12.1 scope: a subprogram nested in another one names the enclosing
/// subprogram's parameters, variables and constants, from two levels down,
/// through a sibling and under recursion (xezim #1102).
#[test]
fn nested_subprogram_uplevel() {
    check("nested_subprogram_uplevel");
}

/// §8.4, §8.5, §12.5: an element or a slice of an attribute's value
/// (`T'image(x)(1)`) as an operand of the overloaded "&".
#[test]
fn image_index_concat() {
    check("image_index_concat");
}

/// §10.5.2.2, §14.7.2: drivers of whole elements of arrays of vectors next
/// to drivers of their bits and slices: source order within a process,
/// one process per element, delayed transactions (xezim-core #208, #210).
#[test]
fn array_word_drivers() {
    check("array_word_drivers");
}

/// §10.5.2.2, §14.7.2: packed record fields preserve descending index
/// order and partial writes; delayed and disjoint drivers retain their
/// independent waveforms, and aggregate initialization is unchanged (#214).
#[test]
fn packed_record_arrays() {
    check("packed_record_arrays");
}

/// §8.4: a packed record field write must check its dynamic array index.
#[test]
fn packed_record_index() {
    check("packed_record_index");
}

/// NUMERIC_STD relational operators on operands with metavalues: the
/// result and the warning of each overload; 'L' and 'H' compare as '0' and
/// '1' (xezim-core #212).
#[test]
fn numeric_meta_compare() {
    check("numeric_meta_compare");
}

/// §10.5.2, §14.7.3: implicit-zero transactions update on the next delta;
/// equal-value writes retain activity, and the last write wins.
#[test]
fn pending_driver_activity_and_delta_replacement() {
    check("pending_activity");
}

/// §4.2.2.3, §10.5.2: a transitive procedure write shares the process's
/// projected waveform, including its delayed transactions.
#[test]
fn pending_driver_transitive_procedure_delay() {
    check("pending_procedure_delay");
}

/// §10.5.2.1, §14.7.3.1: a procedure's force holds the effective value
/// while the ordinary driver continues to update, and release sees it.
#[test]
fn pending_driver_procedure_force_and_release() {
    check("pending_force_procedure");
}

/// §10.5.2.2, §14.7.3: pending whole words and scalar writes preserve
/// source order, including arrays of packed words and equal-value writes.
#[test]
fn pending_partial_write_precedence() {
    check("pending_partial_precedence");
}

/// §16.2.4, §14.7.3: scalar part activity includes equal transactions,
/// excludes untouched siblings, and feeds quiet deadlines before resolution.
#[test]
fn pending_partial_activity_and_quiet() {
    check("pending_partial_activity");
}

/// §10.5.2, §14.7.2, §16.2.4: assertion-driven scalar pending transactions
/// preserve repeated writes, static field/slice order, activity and resolution.
#[test]
fn singleton_pending_scalar_parts() {
    check("singleton_pending_parts");
}

#[test]
fn record_driver_activity() {
    check("record_driver_activity");
}

#[test]
fn disjoint_record_events() {
    check("disjoint_record_events");
}

/// §14.7.5.2: a startup list crossing the batching boundary runs ordinary
/// processes in order before the postponed initialization pass.
#[test]
fn initialization_batch_order() {
    check("initialization_batches");
}

/// §16.2.4: forwarding through signal formals preserves TIME'HIGH before
/// the first event and the previous timestamp on equal-value transactions.
#[test]
fn last_event_through_signal_formals() {
    check("last_event");
}

/// Both edge directions over every pair of STD_ULOGIC values, with the
/// register enable held low and high.
#[test]
fn clock_enable_edges() {
    check("clock_enable_edges");
}

#[test]
fn nested_record_drivers() {
    check("nested_record_drivers");
}

#[test]
fn nested_record_activity() {
    check("nested_record_activity");
}

/// Processes and functions on scalars and arrays of static size compile, on
/// their first call here (`.env`); a function on an array sized at run time
/// stays in the interpreter.
#[test]
fn plain_functions() {
    let log = check("plain_functions");
    let has = |what: &str, function: &str| {
        log.lines().any(|l| {
            l.contains(what)
                && l.split_whitespace()
                    .any(|w| w.starts_with("scope=") && w.ends_with(function))
        })
    };
    assert!(
        has("runs-compiled", "vh_run0"),
        "the process did not compile:\n{log}"
    );
    assert!(
        has("runs-compiled", "_ones"),
        "`ones` did not compile:\n{log}"
    );
    assert!(!has("runs-compiled", "_total"), "`total` compiled:\n{log}");
}

/// §4.2.1, §9.3.5: a process hands the unconstrained array one function
/// returns to the next one, on its first call (`.env`). The process has no
/// such array of its own; compiled, it passed an empty one on and the run
/// stopped with a false bound check failure.
#[test]
fn array_between_calls() {
    check("array_between_calls");
}

/// §9.2.7: two checks fail in one expression, with every function compiled on
/// its first call (`.env`). The run ends at the first; compiled, the second
/// printed its error too.
#[test]
fn two_failed_checks() {
    check("two_failed_checks");
}

/// §4.2.2: a function without a run-time-sized array of its own reaches one
/// through a procedure, on its first call (`.env`).
#[test]
fn array_in_procedure() {
    check("array_in_procedure");
}

/// §14.7.5.3. Clear activity on the next delta, even for idle groups.
#[test]
fn delta_groups() {
    check("delta_groups");
}

/// §14.7.3.2. Apply overlapping writes from one driver before comparing.
#[test]
fn shared_rows() {
    check("shared_rows");
}

/// §10.10. Static loop ranges with nonzero labels and reversed iteration.
#[test]
fn address_loop() {
    check("address_loop");
}

/// §14.7.3.2. Overlapping drivers keep independent values and resolve.
#[test]
fn shared_overlap() {
    check("shared_overlap");
}

/// §14.7.5.3. Sparse element events alongside a timed driver.
#[test]
fn sparse_parts() {
    check("sparse_parts");
}
