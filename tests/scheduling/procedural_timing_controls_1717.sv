// Self-checking test for #1717 (IEEE 1800-2023 §9.4 Procedural Timing Controls).
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);

module top;
  // #9a (§9.4.1): partially unknown multi-bit delay evaluates to 0 delay.
  logic [3:0] d_xz = 4'b010x;
  logic [3:0] d_z  = 4'b101z;

  // #10 (§9.4.2, §6.8): packed-struct member event alias initialized from base.
  typedef struct packed { logic [3:0] a; logic [3:0] b; } ab_t;
  ab_t sab = 0;
  int sab_cnt = 0;
  always @(sab.a) sab_cnt++;

  // #11 (§9.4.2): non-select expression @(x & 0) does not fire when result unchanged.
  logic [7:0] x_sig = 0;
  int and0_cnt = 0;
  always @(x_sig & 8'h00) and0_cnt++;

  // #12 (§9.4.2): event controls on non-virtual object method, queue.size(), $bits(queue).
  class Probe;
    int status = 0;
    int en = 0;
    event cev;
    function int get_status(); return status; endfunction
  endclass
  Probe p;
  int stream[$];
  int t_method = -1, t_qsize = -1, t_bits = -1;

  // #13a (§9.4.2.3): iff guard on class property and class event waits.
  int prop_iff_cnt = 0;
  int cev_iff_cnt = 0;

  // #13b (§9.4.2.2): @* must not include intra-assignment event identifier.
  logic clk = 0;
  logic i2 = 0;
  logic [7:0] b2 = 8'h11, kid2 = 0;
  int intra_star_cnt = 0;
  always @* begin
    intra_star_cnt++;
    kid2 = @(i2) b2;
  end

  // #16 (§9.4.5, §10.4.2): negative/X repeat count & NBA LHS index freeze.
  int arr[2] = '{0, 0};
  int rep_val = 0;
  int rep_x_val = 0;

  initial begin
    p = new;
    // Waiters for #12
    fork
      begin @(p.get_status()); t_method = $time; end
      begin @(stream.size());  t_qsize  = $time; end
      begin @($bits(stream));  t_bits   = $time; end
      // Waiters for #13a
      forever begin @(p.status iff p.en); prop_iff_cnt++; end
      forever begin @(p.cev iff p.en);    cev_iff_cnt++;  end
    join_none

    // #9a checks
    begin
      time t0;
      t0 = $time;
      #(d_xz);
      `CK("delay_4b010x_is_zero", ($time - t0) == 0)
      t0 = $time;
      #(d_z);
      `CK("delay_4b101z_is_zero", ($time - t0) == 0)
    end

    // #10 check: sab.a has NOT fired at t=0
    #1;
    `CK("struct_member_no_t0_fire", sab_cnt == 0)
    sab.b = 4'h1; #1;
    `CK("struct_member_other_field_no_fire", sab_cnt == 0)
    sab.a = 4'h2; #1;
    `CK("struct_member_field_change_fires_once", sab_cnt == 1)
    sab = 8'h22; #1;
    `CK("struct_member_same_val_no_fire", sab_cnt == 1)

    // #11 check: x_sig changes do not fire always @(x_sig & 0)
    x_sig = 8'h55; #1;
    x_sig = 8'haa; #1;
    `CK("expr_and_zero_never_fires", and0_cnt == 0)

    // #12 & #13a checks: nothing unblocked yet
    `CK("method_wait_still_blocked", t_method == -1)
    `CK("qsize_wait_still_blocked", t_qsize == -1)
    `CK("bits_wait_still_blocked", t_bits == -1)

    // Trigger with en == 0 (#13a): must NOT increment prop_iff_cnt or cev_iff_cnt
    p.en = 0;
    p.status = 1;
    -> p.cev;
    #1;
    `CK("method_wait_woke_on_change", t_method > 0)
    `CK("prop_iff_blocked_when_en0", prop_iff_cnt == 0)
    `CK("cev_iff_blocked_when_en0", cev_iff_cnt == 0)

    // Now en == 1 (#13a): must increment both once
    p.en = 1;
    p.status = 2;
    -> p.cev;
    #1;
    `CK("prop_iff_fires_when_en1", prop_iff_cnt == 1)
    `CK("cev_iff_fires_when_en1", cev_iff_cnt == 1)

    // #12 queue.size() and $bits(stream)
    stream.push_back(42);
    #1;
    `CK("qsize_wait_woke_on_push", t_qsize > 0)
    `CK("bits_wait_woke_on_push", t_bits > 0)

    // #13b: toggling i2 (intra event) should NOT re-trigger @* beyond the pending @(i2)
    b2 = 8'h22; #1;
    begin
      int before_i2 = intra_star_cnt;
      i2 = ~i2; #1;
      i2 = ~i2; #1;
      `CK("star_excludes_intra_event_ident", intra_star_cnt == before_i2)
    end

    // #16a: negative & X repeat counts do not OOM and assign immediately
    begin
      int neg = -3;
      logic [3:0] xcnt = 4'b010x;
      rep_val = repeat(neg) @(posedge clk) 77;
      `CK("neg_repeat_blocking_immediate", rep_val == 77)
      rep_x_val <= repeat(xcnt) @(posedge clk) 88;
      #1;
      `CK("x_repeat_nba_immediate", rep_x_val == 88)
    end

    // #16b: NBA intra-event freezes LHS index
    begin
      int idx = 0;
      arr[idx] <= @(posedge clk) 66;
      idx = 1;
      #1 clk = 1;
      #1 clk = 0;
      `CK("nba_intra_event_freezes_lhs_idx", arr[0] == 66 && arr[1] == 0)
    end

    $finish;
  end
endmodule
