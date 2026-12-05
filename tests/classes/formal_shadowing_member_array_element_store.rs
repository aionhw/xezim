//! A compiled class method whose FORMAL shadows a same-named DYNAMIC-ARRAY
//! member must still commit a dotted element store `this.value[idx] = value`
//! to the object's array (issue-1714 / the UVM RAL compiled-path regression:
//! `uvm_reg_item::set_value(uvm_reg_data_t value, ...)` shadows the member
//! `reg_item.value[]`; under `XEZIM_METHOD_TIER=0` the element write was
//! misread as a bare receiver and dropped, so `do_predict`'s later
//! `get_value(0)` read back 0 instead of the written value for every
//! write-type RAL policy).
//!
//! The trigger is the runtime's collection-element dispatch arms reading
//! `handle_reg == 0` as "bare / null receiver": the compiled method's `this`
//! handle lived in register 0, so the DOTTED `this.value[idx]=value` store
//! was routed through the bare `instance_assoc_member` resolution, whose
//! formal-shadow guard returned None. The fix keeps `this` out of register 0.
use std::process::Command;

const DESIGN: &str = r#"
class reg_item;
  bit [63:0] value[];
  function new();
    value = new[1];
    value[0] = 0;
  endfunction
  function void set_value(bit [63:0] value, int unsigned idx = 0);
    if (idx < this.value.size()) begin
      this.value[idx] = value;
    end else begin
      this.value = new[idx+1](this.value);
      this.value[idx] = value;
    end
  endfunction
  function bit [63:0] get_value(int unsigned idx = 0);
    if (idx < this.value.size()) return this.value[idx];
    else return 0;
  endfunction
endclass

reg_item rw;

module top;
  initial begin
    rw = new;
    rw.set_value(64'h0F, 0);
    rw.set_value(64'hF0, 1);
    $display("T|0:%0h 1:%0h  get0:%0h get1:%0h", rw.value[0], rw.value[1], rw.get_value(0), rw.get_value(1));
    if (rw.value[0] == 64'h0F && rw.value[1] == 64'hF0) $display("TAG_PASS");
    else $display("TAG_FAIL");
  end
endmodule
"#;

fn run(compile: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_shadow_member_array_store_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .env("XEZIM_COMPILE_METHODS", compile)
        .env("XEZIM_METHOD_TIER", "0")
        .env_remove("XEZIM_METHOD_CACHE")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

#[test]
fn formal_shadowing_member_array_element_store_persists_on_both_tiers() {
    for compile in ["0", "1"] {
        let log = run(compile);
        let tag = log.lines().find(|l| l.starts_with("TAG_")).unwrap_or("");
        assert_eq!(tag, "TAG_PASS", "XEZIM_COMPILE_METHODS={compile}");
        let line = log
            .lines()
            .find(|l| l.starts_with("T|"))
            .expect("T| result line");
        assert_eq!(
            line,
            "T|0:f 1:f0  get0:f get1:f0",
            "XEZIM_COMPILE_METHODS={compile}"
        );
    }
}