# VHDL reference designs

Each `<name>.vhd` is checked against GHDL, the reference VHDL simulator:
`<name>.golden` is GHDL's standard output and `<name>.exit` its exit status,
both produced by `./regen.sh` (GHDL 4.1, `--std=08`); `simulation.rs` runs
each through xezim and compares.

The top unit of `<name>.vhd` is named `<name>`: an entity, or a
configuration declaration that configures one. `<name>.args`, when present,
holds run options (GHDL's, which xezim accepts too) for both simulators.

`generic_subprograms.golden` is written by hand from the LRM: GHDL 4.1
cannot call instantiated generic subprograms (it reports an internal
error), so `regen.sh` reports it as failed and leaves the golden alone.

`array_between_calls.golden`, `plain_functions.golden` and
`two_failed_checks.golden` are xezim's output, checked by hand against the LRM
and not yet with GHDL. `array_in_procedure.golden` was calculated outside the
simulator and not checked with GHDL either.

`wide_record_fields.golden` is xezim's output, checked by hand against the LRM
and not yet with GHDL.
