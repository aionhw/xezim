//! §11.4.7 / §18.5 — `<->` in a constraint. An instruction generator's
//! transaction class maps each instruction to its encoding fields with a
//! table of biconditionals (`(op == LD_W) <-> (opcode == LOAD && ... &&
//! imm == 32'hCAFE_F00D)`). The joint solver left each row to the evaluator,
//! which judges it only once every variable on both sides is fixed, so the
//! table was searched blind: the search ran out of budget, the per-variable
//! trials could not hit a 32-bit field either, and every randomize() call
//! returned 0. A biconditional now translates as `if (a) b else !b`, which
//! propagates in both directions. The budget plusargs only keep the failure
//! short; a solved call does not reach them.

const SRC: &str = r#"
typedef enum {LD_B, LD_W, ST_B, ST_W, OP_NONE} op_e;
typedef enum logic [6:0] {LOAD = 7'h07, STORE = 7'h27, ALU = 7'h57} opc_e;
class instr;
  rand op_e op;
  rand opc_e opcode;
  rand bit [2:0] width;
  rand bit [1:0] mop;
  rand bit [4:0] rs2;
  rand bit [31:0] imm;
  rand bit vm;
  constraint c_order { solve opcode before op; }
  constraint c_table {
    (op == LD_B) <-> (opcode == LOAD && width == 3'd0 && mop == 2'd0 && rs2 == 5'd0);
    (op == LD_W) <-> (opcode == LOAD && width == 3'd6 && mop == 2'd0 && rs2 == 5'd0
                      && imm == 32'hCAFE_F00D);
    (op == ST_B) <-> (opcode == STORE && width == 3'd0 && mop == 2'd2 && vm == 1);
    (op == ST_W) <-> (opcode == STORE && width == 3'd6 && mop == 2'd2
                      && imm == 32'h1234_5678);
  }
  function bit row_ok();
    case (op)
      LD_B: return opcode == LOAD && width == 0 && mop == 0 && rs2 == 0;
      LD_W: return opcode == LOAD && width == 6 && mop == 0 && rs2 == 0 && imm == 32'hCAFE_F00D;
      ST_B: return opcode == STORE && width == 0 && mop == 2 && vm == 1;
      ST_W: return opcode == STORE && width == 6 && mop == 2 && imm == 32'h1234_5678;
      default: return 0;
    endcase
  endfunction
endclass
module top;
  instr t;
  op_e set[$];
  int ok, good;
  initial begin
    t = new;
    ok = 0; good = 0;
    repeat (8) begin
      ok += t.randomize() with { op == LD_W; };
      good += t.row_ok();
    end
    $display("ld_w: ok=%0d good=%0d imm=%h", ok, good, t.imm);
    set = '{ST_B, ST_W};
    ok = 0; good = 0;
    repeat (8) begin
      ok += t.randomize() with { op inside {set}; };
      good += t.row_ok() && t.op inside {ST_B, ST_W};
    end
    $display("store: ok=%0d good=%0d", ok, good);
    // The fields force the row: `b` true makes `a` true.
    ok = t.randomize() with {
      opcode == STORE; width == 3'd6; mop == 2'd2; imm == 32'h1234_5678;
    };
    $display("reverse: ok=%0d op=%s", ok, t.op.name());
    // A negated biconditional: `vm` false makes the other side true.
    ok = t.randomize() with { !((imm == 32'hDEAD_BEEF) <-> (vm == 1)); vm == 0; op == OP_NONE; };
    $display("negated: ok=%0d imm=%h", ok, t.imm);
    ok = 0; good = 0;
    repeat (64) begin
      ok += t.randomize() with { op != OP_NONE; };
      good += t.row_ok();
    end
    $display("any: ok=%0d good=%0d", ok, good);
    // A `<->` as an operand of `&` or `|` (§11.4.5): the other operand pins
    // a 32-bit field, so the item must decompose rather than be sampled.
    ok = t.randomize() with {
      ((vm == 1) <-> (width == 3'd6)) & (imm == 32'h0BAD_CAFE); op == OP_NONE;
    };
    $display("bitand: ok=%0d imm=%h iff=%0d", ok, t.imm, (t.vm == 1) == (t.width == 6));
    ok = t.randomize() with {
      !(((vm == 1) <-> (width == 3'd6)) | (imm != 32'h0BAD_CAFE)); op == OP_NONE;
    };
    $display("bitor: ok=%0d imm=%h iff=%0d", ok, t.imm, (t.vm == 1) == (t.width == 6));
    // Still infeasible when the row's field is pinned elsewhere.
    ok = t.randomize() with { op == LD_W; imm == 0; };
    $display("conflict: ok=%0d", ok);
    $display("done");
  end
endmodule
"#;

#[test]
fn biconditional_decode_table_solves() {
    let plusargs = [
        "+xezim_rand_trials=8".to_string(),
        "+xezim_rand_timeout=2".to_string(),
    ];
    let out: Vec<String> = xezim::simulate_multi(
        &[SRC.to_string()],
        1000,
        None,
        &[],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &plusargs,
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
    .expect("simulate failed")
    .output
    .iter()
    .map(|o| o.message.clone())
    .collect();
    assert_eq!(
        out,
        vec![
            "ld_w: ok=8 good=8 imm=cafef00d",
            "store: ok=8 good=8",
            "reverse: ok=1 op=ST_W",
            "negated: ok=1 imm=deadbeef",
            "any: ok=64 good=64",
            "bitand: ok=1 imm=0badcafe iff=1",
            "bitor: ok=1 imm=0badcafe iff=0",
            "conflict: ok=0",
            "done",
        ],
        "{out:?}"
    );
}

/// Twenty nested `<->` would cost 2**20 translations of the innermost
/// operands; past the depth bound the item is judged whole instead, and the
/// call still solves.
const CHAIN_SRC: &str = r#"
`define CHAIN (b[0] <-> (b[1] <-> (b[2] <-> (b[3] <-> (b[4] <-> (b[5] <-> (b[6] <-> \
  (b[7] <-> (b[8] <-> (b[9] <-> (b[10] <-> (b[11] <-> (b[12] <-> (b[13] <-> (b[14] <-> \
  (b[15] <-> (b[16] <-> (b[17] <-> (b[18] <-> (b[19] <-> b[20]))))))))))))))))))))
class chain;
  rand bit [20:0] b;
  constraint c_chain { `CHAIN; }
  function bit holds();
    return `CHAIN;
  endfunction
endclass
module top;
  chain c;
  int ok;
  initial begin
    c = new;
    ok = 0;
    repeat (4) ok += c.randomize() && c.holds();
    $display("chain: ok=%0d", ok);
  end
endmodule
"#;

#[test]
fn deeply_nested_biconditionals_still_solve() {
    let out: Vec<String> = xezim::simulate(CHAIN_SRC, 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect();
    assert_eq!(out, vec!["chain: ok=4"], "{out:?}");
}
