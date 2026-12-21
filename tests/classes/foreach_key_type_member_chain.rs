//! §12.7.3, §6.19.5.6: a `foreach` over an associative-array property reached
//! through a chain of handles (`e.cfg.files[k]`, `this.cfg.files[k]`,
//! `objs[1].files[k]`) gives the loop variable the collection's KEY type.
//! The key type is recorded on the property's declaring class, which is the
//! class of the whole prefix (`e.cfg`); xezim took the chain's head (`e`),
//! missed the key type, and `k.name()` fell to a by-value scan over every
//! enum, printing a member of an unrelated one (`ADD` for `MemROM`). The same
//! anchor fixes a class key's type (`$typename`). Every expected line is
//! Verilator 5.046's output.

use xezim::simulate;

const SRC: &str = r#"
module tb;
  // More members than mem_e, so a by-value scan over every enum picks it.
  typedef enum logic [7:0] { ADD, SUB, XOR, OR_OP } fu_op_e;
  typedef enum { MemROM, MemSRAM, MemDRAM } mem_e;

  class key_c;
    int id;
  endclass

  class cfg_c;
    string files[mem_e];
    int grid[mem_e][2];
    bit seen[key_c];
  endclass

  class env_c;
    cfg_c cfg;
    function void show();
      foreach (this.cfg.files[k]) $display("T|this.cfg.files %0d %s", k, k.name());
    endfunction
  endclass

  class top_c;
    env_c env;
    function void show();
      foreach (env.cfg.files[k]) $display("T|env.cfg.files %0d %s", k, k.name());
    endfunction
  endclass

  initial begin
    top_c t = new;
    cfg_c objs[2];
    key_c kh = new;
    mem_e mv = MemROM;
    fu_op_e f = SUB;
    t.env = new;
    t.env.cfg = new;
    t.env.cfg.files[MemROM] = "rom";
    t.env.cfg.files[MemDRAM] = "dram";
    t.env.cfg.grid[MemSRAM][0] = 2;
    t.env.cfg.grid[MemSRAM][1] = 3;
    t.env.cfg.seen[kh] = 1;
    objs[1] = new;
    objs[1].files[MemSRAM] = "sram";
    foreach (t.env.cfg.files[k]) $display("T|t.env.cfg.files %0d %s", k, k.name());
    foreach (t.env.cfg.files[k])
      $display("T|t.env.cfg.files typename %0d", $typename(k) == $typename(mv));
    foreach (t.env.cfg.grid[k, i]) $display("T|t.env.cfg.grid %s %0d", k.name(), i);
    foreach (t.env.cfg.seen[o])
      $display("T|t.env.cfg.seen typename %0d", $typename(o) == $typename(kh));
    t.show();
    t.env.show();
    foreach (objs[1].files[k]) $display("T|objs[1].files %0d %s", k, k.name());
    foreach (objs[n])
      if (objs[n] != null)
        foreach (objs[n].files[k]) $display("T|objs[%0d].files %s", n, k.name());
    $display("T|decoy %s", f.name());
  end
endmodule
"#;

/// The loop variable of a `foreach` over a property reached through a
/// member chain, a `this`-rooted chain or an array element has the key's
/// enum or class type (§12.7.3), so `name()` reflects that enum (§6.19.5.6).
#[test]
fn foreach_key_type_through_member_chain() {
    let sim = simulate(SRC, 10).expect("simulate failed");
    let got: Vec<String> = sim
        .output
        .iter()
        .filter(|o| o.message.starts_with("T|"))
        .map(|o| o.message.clone())
        .collect();
    let want = [
        "T|t.env.cfg.files 0 MemROM",
        "T|t.env.cfg.files 2 MemDRAM",
        "T|t.env.cfg.files typename 1",
        "T|t.env.cfg.files typename 1",
        "T|t.env.cfg.grid MemSRAM 0",
        "T|t.env.cfg.grid MemSRAM 1",
        "T|t.env.cfg.seen typename 1",
        "T|env.cfg.files 0 MemROM",
        "T|env.cfg.files 2 MemDRAM",
        "T|this.cfg.files 0 MemROM",
        "T|this.cfg.files 2 MemDRAM",
        "T|objs[1].files 1 MemSRAM",
        "T|objs[1].files MemSRAM",
        "T|decoy SUB",
    ];
    assert_eq!(got, want);
}

const SHADOW_SRC: &str = r#"
module tb;
  typedef enum logic [7:0] { ADD, SUB, XOR, OR_OP } fu_op_e;
  typedef enum { MemROM, MemSRAM, MemDRAM } mem_e;

  class key_c;
    int id;
  endclass
  class other_c;
    int id;
  endclass

  class cfg_c;
    string files[mem_e];
    bit seen[key_c];
  endclass

  class user_c;
    cfg_c cfg;
    function void show(key_c kh);
      // Same name as cfg's property, another key type.
      int files[fu_op_e];
      files[XOR] = 1;
      foreach (cfg.files[k]) $display("T|cfg.files %0d %s", k, k.name());
      foreach (files[k]) $display("T|local files %0d %s", k, k.name());
      foreach (cfg.seen[o]) $display("T|cfg.seen typename %0d", $typename(o) == $typename(kh));
    endfunction
  endclass

  // Same name as cfg's property, another key type.
  bit seen[other_c];

  initial begin
    user_c u = new;
    key_c kh = new;
    other_c oh = new;
    u.cfg = new;
    u.cfg.files[MemROM] = "rom";
    u.cfg.files[MemDRAM] = "dram";
    u.cfg.seen[kh] = 1;
    seen[oh] = 1;
    u.show(kh);
    foreach (u.cfg.seen[o]) $display("T|u.cfg.seen typename %0d", $typename(o) == $typename(kh));
    foreach (seen[o]) $display("T|module seen typename %0d", $typename(o) == $typename(oh));
  end
endmodule
"#;

/// A local or module-scope array named like the property does not lend the
/// loop variable its key type: `foreach (cfg.files[k])` takes the type
/// `cfg`'s class declares for `files` (§12.7.3), while the same-named array
/// keeps its own, for an enum key and a class key alike.
#[test]
fn foreach_key_type_ignores_same_named_local() {
    let sim = simulate(SHADOW_SRC, 10).expect("simulate failed");
    let got: Vec<String> = sim
        .output
        .iter()
        .filter(|o| o.message.starts_with("T|"))
        .map(|o| o.message.clone())
        .collect();
    let want = [
        "T|cfg.files 0 MemROM",
        "T|cfg.files 2 MemDRAM",
        "T|local files 2 XOR",
        "T|cfg.seen typename 1",
        "T|u.cfg.seen typename 1",
        "T|module seen typename 1",
    ];
    assert_eq!(got, want);
}
