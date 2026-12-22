# Power intent (UPF)

xezim reads IEEE 1801 (Unified Power Format) files and simulates the power
intent alongside the RTL: supply nets carry a state and a voltage, power
switches gate them, isolation cells clamp domain outputs, retained registers
keep their values, and a declared power state reports the state its supplies
are in. Power-down corrupts four-state logic and empties unretained queues,
dynamic arrays and associative arrays in the domain.

## Flags

| Flag | Meaning |
|---|---|
| `--upf <file>` | Load a UPF file. Repeat for several files; `load_upf` inside a file resolves relative to that file. |
| `--upf-top </path/to/instance>` | The design instance the UPF scope (`set_design_top`) refers to. Without it the first instance of the `set_design_top` module is used. |
| `XEZIM_UPF_DUMP=1` | Print the generated power-aware glue. |

    xezim --simulate -s tb --upf power.upf --upf-top /tb/dut/core rtl.v tb.sv

A complete runnable example (switched domain, header switch, isolation and
retention) lives in `examples/upf/`; `./examples/upf/run.sh` simulates it and
`tests/upf/` covers the flow in the regression suite.

## Driving supplies from the testbench

The testbench controls the supply ports through the standard `UPF` package
(IEEE 1801 §11.2.4), which xezim provides automatically when `--upf` is given:

```systemverilog
import UPF::*;
initial begin
  st = supply_on("/tb/dut/core/VDD", 1.0);   // state FULL_ON, 1.0 V
  st = supply_on("/tb/dut/core/VSS", 0.0);
  ...
  st = supply_off("/tb/dut/core/VDD");
end
```

| Function | Effect |
|---|---|
| `supply_on(path, volts = 1.0)` | Supply port goes FULL_ON at the given voltage. |
| `supply_off(path)` | Supply port goes OFF. |
| `supply_partial_on(path, volts)` | Supply port goes PARTIAL_ON at the given voltage. |
| `get_supply_on_state(path)` | 1 while the net is FULL_ON. With `set_partial_on_translation FULL_ON`, PARTIAL_ON also returns 1. |
| `get_supply_voltage(path)` | The net's voltage as a real. |
| `get_power_state(domain)` | The name of the first `add_power_state` state whose expression holds — a supply expression over the domain supplies, or a system-level `-logic_expr` over other power states — or `UNDETERMINED`. An unknown domain is an error. |

Paths are `/top/inst/.../NET`, the dotted form, or a net name relative to the
UPF scope.

## Commands

Simulated:

| Command | Behaviour |
|---|---|
| `create_supply_net`, `create_supply_port`, `connect_supply_net`, `set_domain_supply_net` | Each net carries a supply state and voltage. Supply ports propagate state and voltage between connected nets across instance boundaries. With `-domain`, the net or port is declared in that domain's definition scope. |
| `create_supply_set`, `associate_supply_set` | Named sets keep their `-function {power <net>}` / `-function {ground <net>}` members, and `-handle {PD.primary}` associates a set with a domain handle; any other handle is reported. A reference to an undeclared set, net, domain or handle is reported. |
| `create_power_switch` | The output resolves each enabled input contribution. Explicit error states, conflicting voltages, and unknown referenced controls on powered inputs produce UNDETERMINED. `-on_partial_state` can contribute PARTIAL_ON. |
| `create_power_domain -elements` | When the primary power or ground leaves FULL_ON, affected four-state variables, nets and outputs become `x`. Unretained queues, dynamic arrays and associative arrays become empty, including collections declared through typedefs. `-elements {.}` names the scope instance itself. A domain without a primary supply is always on. |
| `set_isolation`, `set_isolation_control` | With the isolation supply on and the control active, the selected inputs and outputs read their `-clamp_value` at the domain boundary. A supply loss corrupts the isolated value. Releasing the control with isolation power on restores the drivers. `-applies_to` selects inputs, outputs or both. `-update` adds elements and merges options into the named strategy. A domain that powers down with its isolation control inactive is reported. |
| `set_isolation -clamp_value latch` | A keeper register samples each isolated lane while isolation is active and the port holds that value, so the port keeps the pre-power-down value instead of `x`. Dynamic storage keeps the corruption behaviour and is reported, because a keeper needs a static lane shape. |
| `set_retention` (+ `set_retention_control`) | Retained elements keep their values through power-down, and a selected queue or array is exempt from the power-down emptying. Explicit save and restore events capture and restore the saved state. `-save_condition` and `-restore_condition` gate one event, `-retention_condition` gates both. A save with the domain unpowered or a restore without a saved value is reported. `-no_retention` overrides a retention selection and `-exclude_elements` removes children or signals from its strategy. |
| `add_port_state`, `create_pst`, `add_pst_state` | Port states give a supply net its named states and voltages. A PST advances from the supply nets, and `UPF::get_pst_state(pst)` reports the matching state in declaration order. A PST state whose supply cannot be resolved stays report-only, and an unknown supply set is reported. |
| `add_power_state` | The object may be a power domain, a supply set or a `<domain>.<slot>` handle. A domain state compiles into a predicate over the domain supplies (`power`/`ground` resolve through the primary supply set, `PD.primary.power` through the domain handle) or, with `-logic_expr`, into a conjunction of `<object> == <state>` terms over the states already declared; `-logic_expr` wins when a state carries both. A supply-set state is the predicate its own nets satisfy. States are matched in declaration order, the current state is logged on every supply change and exposed through `UPF::get_power_state`. `-illegal` states are reported and never selected, `-simstate` is accepted on a supply-set state (it qualifies the supply, not the domain) and reported when it is written on a domain state, and `-complete` is reported as not part of the command. A state expression that names an unresolvable supply or state stays report-only. |
| `set_level_shifter` | `-domain`, `-elements`, `-input_supply`, `-output_supply`, `-internal_supply`, `-applies_to`, `-applies_to_boundary` and `-location` are kept and reported. The rail options take a supply set reference (`PD.primary`, `SS`), so the comparison reads the power nets those sets provide. Shifting stays transparent, but an input rail above its output rail is reported while both supplies are on. An unknown domain, or a rail that is neither a supply set nor a supply net, is reported. |
| `create_logic_net`, `create_logic_port`, `connect_logic_net` | Logic nets and ports are modelled as metadata, so `connect_logic_net` reports a net or port that was never created. |
| `load_upf [-scope {inst ...}]` | Nested files load relative to the loading file; with `-scope` their commands run separately in each named instance, and a `set_design_top` inside them names that instance's module. |
| `set_scope`, `set`, `$var`, `puts` | Tcl subset: braces, quotes, `\` continuation, `#` comments, `;` separators, variable substitution. |

`upf_version` must be `<major>.<minor>` and is more than metadata: it selects
the option set the file is checked against (see *IEEE 1801 revisions* below).
`set_simstate_behavior` is validated and reported without runtime effect: the
named domain must exist, or `-domain` or a preceding domain scope names it.

Parsed and reported only (no runtime effect): `set_port_attributes`,
`set_design_attributes`. Any other command is skipped with a warning, so a
full-flow UPF set (constraints, configuration and implementation files chained
by `load_upf -scope`) loads and the simulated subset applies.

Each power-down transition clears queues, dynamic arrays and associative
arrays that no retention strategy selects, including those in fixed array
rows; a selected collection keeps its elements. A write to a collection during
the off interval can populate it again.

## IEEE 1801 revisions

The `upf_version` value names the revision the file is written against
(`2.0` = IEEE 1801-2009, `2.1` = 1801-2013, `3.0` = 1801-2015, `3.1` =
1801-2018), and the option set of several commands changed between revisions.
An option that does not belong to the declared revision is reported with the
declared revision and the neighbouring spelling, rather than being accepted
silently:

| Change | UPF 2.1 | UPF 3.0 | UPF 3.1 |
|---|---|---|---|
| `set_level_shifter` rails | `-input_supply_set`, `-output_supply_set`, `-internal_supply_set` | same | `-input_supply`, `-output_supply`, `-internal_supply` |
| `set_level_shifter` boundary | — | `-applies_to_boundary <lower\|upper\|both>` | same |
| `set_level_shifter -location` | `self\|other\|parent\|automatic\|fanout\|fanin\|sibling` | `self\|other\|parent\|fanout` | same |
| `set_isolation` supply | `-isolation_supply_set` | same | `-isolation_supply` |

Both spellings of a renamed option are parsed, so a file that mixes them still
loads; only the diagnostic depends on the revision. A file without
`upf_version` is parsed with the newest spelling of each option and is not
revision-checked.

## Reporting

Elaboration prints a `[UPF]` summary (scope, supply nets, switches, domains
with their corruptible-signal count, retained and exempt elements, isolation
strategies, PSTs, power states, level shifters and the validated metadata)
followed by warnings for anything unresolved. During simulation every power
event is logged with the `[UPF] Time: ...` prefix: supply changes, switch
state, domain power-up/down, power-state changes, isolation enable/disable,
retention save/restore (including events outside the powered window) and
isolation-control checks.

## Not modelled

Level shifters and isolation are not inserted into the netlist: shifting stays
transparent (only the voltage relation is reported) and the `latch` clamp is
approximated with a keeper register rather than a library cell. Supply-set
functions are only understood where a power-state or PST expression needs
them, `set_port_attributes` and `set_design_attributes` are reported without
effect, and some selections inside instance arrays or generate blocks fall back
to the enclosing element.
