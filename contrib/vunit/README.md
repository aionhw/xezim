# vunit-xezim

[VUnit](https://vunit.github.io) simulator interface for xezim (experimental, Verilog and
SystemVerilog only). It is a VUnit package, see "Simulator Packages" in the VUnit documentation.

## Use

```bash
pip install ./contrib/vunit     # needs VUnit with simulator packages (5.0.0.dev16 or later)
```

```python
from vunit import VUnit

vu = VUnit.from_argv()
vu.add_package("vunit-xezim", allow_setup=True)   # before anything that selects the simulator
lib = vu.add_library("lib")
vu.add_verilog_builtins()
lib.add_source_files("tb_*.sv")
vu.main()
```

Select it with `VUNIT_SIMULATOR=xezim`. `xezim` is found from `PATH`, `VUNIT_XEZIM_PATH`, or the
`XEZIM` variable.

- Each compile runs `xezim --parse`, each test `xezim --simulate -s <top> -G/<top>/<generic>=...`, so
  `runner_cfg` reaches the test bench as a parameter override. Simulation uses one compilation unit.
  Include paths, defines and `xezim.compile_flags` apply across that unit. Conflicting values for a
  define are rejected.
- The exit code is not used (`has_valid_exit_code()` is false): VUnit's runner ends a passing test with `$stop`, which
  xezim reports as exit code 1.
- `--gui`: xezim has no GUI. The run writes an FST waveform (`--fst`) that opens in the viewer
  (GTKWave, Surfer, ...), also after a nonzero exit code. Only FST is supported.
- Options: `xezim.compile_flags`, `xezim.sim_flags`, `xezim.viewer.gui`, `xezim.viewer_script.gui`.
- Needs an xezim that includes aionhw/xezim#1897 and aionhw/xezim-core#344, or the VUnit
  `examples/verilog/uart` fails.

## Test

```bash
cd contrib/vunit && python -m pytest tests     # no xezim needed, the tests mock it
```

## License

These files derive from VUnit and are under the Mozilla Public License 2.0 (see the file headers), not the license of the
rest of this repository.
