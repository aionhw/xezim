// IEEE 1800-2023 §11.4.14.1, §11.4.14.3, §11.4.14.4: an associative array in
// a stream is streamed entry by entry in index order, a collection of
// collections element by element row by row; unpacking writes an associative
// array's present entries in index order and resizes the first queue or
// dynamic-array row to take the stream, leaving the later dynamic rows empty.
class holder;
  int aa[int]; int qa[2][$]; byte da[2][];
  function bit [127:0] pack_aa(); return {>>{aa}}; endfunction
  function void unpack_qa(bit [95:0] v); {>>{qa}} = v; endfunction
endclass
module top;
  int aa[int]; int qa[2][$]; byte da[2][]; bit [3:0] ba[int]; int sa[string];
  int ua[int]; int uq[2][$]; byte ud[2][];
  holder h;
  bit [127:0] v;
  int errors;
  task automatic check(string what, logic [255:0] got, logic [255:0] exp);
    if (got === exp) $display("T|PASS|%s", what);
    else begin
      $display("T|FAIL|%s got %h expected %h", what, got, exp);
      errors++;
    end
  endtask
  initial begin
    aa[1] = 1; aa[7] = 2; aa[9] = 3; qa[1].push_back(5); qa[0] = '{1, 2};
    da[0] = new[3]; da[0][1] = 8'h77; ba[2] = 1; ba[5] = 2; sa["b"] = 2; sa["a"] = 1;
    v = {>>{aa}}; check("associative array", v, 128'h00000001000000020000000300000000);
    v = {<<32{aa}}; check("associative array, words reversed", v, 128'h00000003000000020000000100000000);
    v = {>>{qa}}; check("queue rows", v, 128'h00000001000000020000000500000000);
    v = {<<8{qa}}; check("queue rows, bytes reversed", v, 128'h05000000020000000100000000000000);
    v = {>>{da}}; check("dynamic rows", v, 128'h00770000000000000000000000000000);
    v = {>>{ba}}; check("associative array of 4-bit elements", v, 128'h12000000000000000000000000000000);
    v = {>>{sa}}; check("string-keyed array", v, 128'h00000001000000020000000000000000);
    v = {>>{8'hAB, aa}}; check("after a vector", v, 128'hab000000010000000200000003000000);
    ua[3] = 0; ua[4] = 0;
    {>>{ua}} = 64'h11111111_22222222;
    check("unpack into an associative array", {ua[3], ua[4], 32'(ua.num())}, {32'h11111111, 32'h22222222, 32'd2});
    uq[0] = '{0}; uq[1] = '{0, 0};
    {>>{uq}} = 96'h1_00000002_00000003;
    check("unpack into queue rows", {uq[0][0], uq[0][1], uq[0][2], 32'(uq[0].size()), 32'(uq[1].size())},
          {32'd1, 32'd2, 32'd3, 32'd3, 32'd0});
    ud[0] = new[1]; ud[1] = new[2];
    {>>{ud}} = 24'hAABBCC;
    check("unpack into dynamic rows", {ud[0][0], ud[0][1], ud[0][2], 8'(ud[0].size()), 8'(ud[1].size())},
          {8'hAA, 8'hBB, 8'hCC, 8'd3, 8'd0});
    h = new; h.aa[2] = 32'h0a; h.aa[1] = 32'h0b;
    v = {>>{h.aa}}; check("property associative array", v, 128'h0000000b0000000a0000000000000000);
    check("method pack", h.pack_aa(), 128'h0000000b0000000a0000000000000000);
    h.unpack_qa(96'h4_00000005_00000006);
    check("method unpack", {h.qa[0][0], h.qa[0][2], 32'(h.qa[0].size()), 32'(h.qa[1].size())},
          {32'd4, 32'd6, 32'd3, 32'd0});
    $display("T|SUMMARY|%0d", errors);
  end
endmodule
