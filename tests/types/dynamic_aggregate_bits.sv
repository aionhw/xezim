// IEEE 1800-2023 §20.6.2: `$bits` of a dynamically sized operand is the size
// of what it holds now, 0 when it is empty: an associative array counts its
// entries and a collection of collections the elements of every row.
class pt;
  int aa[int]; int qa[2][$]; byte da[2][]; int ea[string]; bit [3:0] ba[int];
  function int b_aa(); return $bits(aa); endfunction
  function int b_qa(); return $bits(qa); endfunction
  function int b_row(); return $bits(qa[0]); endfunction
endclass
module top;
  int aa[int]; int qa[2][$]; byte da[2][]; int ea[string]; bit [3:0] ba[int];
  pt p;
  int errors, n_always;
  bit go;
  always @(go) n_always = $bits(aa) + $bits(qa);
  task automatic check(string what, int got, int exp);
    if (got == exp) $display("T|PASS|%s", what);
    else begin
      $display("T|FAIL|%s got %0d expected %0d", what, got, exp);
      errors++;
    end
  endtask
  initial begin
    p = new;
    check("empty associative array", $bits(aa), 0);
    check("empty queue rows", $bits(qa), 0);
    check("empty dynamic rows", $bits(da), 0);
    check("empty string-keyed array", $bits(ea), 0);
    check("empty property associative array", $bits(p.aa), 0);
    check("empty property queue rows", $bits(p.qa), 0);
    check("empty property dynamic rows", $bits(p.da), 0);
    check("empty method associative array", p.b_aa(), 0);
    aa[1] = 1; aa[7] = 2; aa[9] = 3; qa[1].push_back(5); qa[0] = '{1, 2}; da[0] = new[3];
    ea["x"] = 4; ba[2] = 1; ba[5] = 2;
    p.aa[1] = 1; p.aa[7] = 2; p.aa[9] = 3; p.qa[1].push_back(5); p.qa[0] = '{1, 2};
    p.da[0] = new[3]; p.ea["x"] = 4; p.ba[2] = 1; p.ba[5] = 2;
    check("associative array", $bits(aa), 96);
    check("queue rows", $bits(qa), 96);
    check("dynamic rows", $bits(da), 24);
    check("string-keyed array", $bits(ea), 32);
    check("associative array of 4-bit elements", $bits(ba), 8);
    check("property associative array", $bits(p.aa), 96);
    check("property queue rows", $bits(p.qa), 96);
    check("property dynamic rows", $bits(p.da), 24);
    check("property string-keyed array", $bits(p.ea), 32);
    check("property associative array of 4-bit elements", $bits(p.ba), 8);
    check("method associative array", p.b_aa(), 96);
    check("method queue rows", p.b_qa(), 96);
    check("method row", p.b_row(), 64);
    check("row", $bits(qa[0]), 64);
    check("property row", $bits(p.qa[0]), 64);
    check("element", $bits(aa[7]), 32);
    go = 1;
    #1 check("always block", n_always, 192);
    aa.delete(7); p.qa[1].delete();
    check("after delete", $bits(aa), 64);
    check("after row delete", $bits(p.qa), 64);
    $display("T|SUMMARY|%0d", errors);
  end
endmodule
