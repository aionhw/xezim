// §8.14: a derived class's property hides the base-class property of the same name; both exist.
// Each base/derived pair: base methods use the base's member, derived methods the derived one.
class item; int id; function new(int i); id = i; endfunction virtual function string kind(); return "item"; endfunction endclass
class big extends item; function new(int i); super.new(i); endfunction virtual function string kind(); return "big"; endfunction endclass
`define PAIR(N, BDECL, BPUT, BGET, DDECL, DPUT, DGET) \
class b_``N; BDECL; \
  function void bput(); BPUT; endfunction \
  function int bget(); return BGET; endfunction endclass \
class d_``N extends b_``N; DDECL; \
  function void dput(); DPUT; endfunction \
  function int dget(); return DGET; endfunction endclass
`PAIR(assoc_queue, int p[string], p["a"]=5, p.num()*100+p["a"], int p[$], p.push_back(7), p.size()*100+p[p.size()-1])
`PAIR(queue_assoc, int p[$], p.push_back(5), p.size()*100+p[0], int p[string], p["a"]=7, p.num()*100+p["a"])
`PAIR(queue_queue, int p[$], p.push_back(5), p.size()*100+p[0], int p[$], p.push_back(7), p.size()*100+p[0])
`PAIR(assoc_assoc, int p[string], p["a"]=5, p.num()*100+p["a"], int p[int], p[3]=7, p.num()*100+p[3])
`PAIR(dyn_queue, int p[], p=new[1]('{5}), p.size()*100+p[0], int p[$], p.push_back(7), p.size()*100+p[0])
`PAIR(fixed_queue, int p[2], p[1]=5, p[1], int p[$], p.push_back(7), p.size()*100+p[0])
`PAIR(int_queue, int p, p=5, p, int p[$], p.push_back(7), p.size()*100+p[0])
`PAIR(queue_int, int p[$], p.push_back(5), p.size()*100+p[0], int p, p=7, p)
`PAIR(assoc_int, int p[string], p["a"]=5, p.num()*100+p["a"], int p, p=7, p)
`PAIR(int_assoc, int p, p=5, p, int p[string], p["a"]=7, p.num()*100+p["a"])
`PAIR(int_int, int p, p=5, p, int p, p=7, p)
`PAIR(hnd_assoc_queue, item p[string], begin item t = new(5); p["a"]=t; end, p.num()*100+p["a"].id, big p[$], begin big t = new(7); p.push_back(t); end, p.size()*100+p[p.size()-1].id)
`define RUN(N, B, D) begin d_``N o = new; b_``N bh; int e = 0; bh = o; \
  o.dput(); o.bput(); \
  if (o.dget() != D) begin e++; $display("FAIL %s derived %0d want %0d", `"N`", o.dget(), D); end \
  if (o.bget() != B) begin e++; $display("FAIL %s base %0d want %0d", `"N`", o.bget(), B); end \
  if (bh.bget() != B) begin e++; $display("FAIL %s base via base handle %0d want %0d", `"N`", bh.bget(), B); end \
  if (e == 0) $display("PASS %s", `"N`"); end
module top; initial begin
  `RUN(assoc_queue, 105, 107)
  `RUN(queue_assoc, 105, 107)
  `RUN(queue_queue, 105, 107)
  `RUN(assoc_assoc, 105, 107)
  `RUN(dyn_queue, 105, 107)
  `RUN(fixed_queue, 5, 107)
  `RUN(int_queue, 5, 107)
  `RUN(queue_int, 105, 7)
  `RUN(assoc_int, 105, 7)
  `RUN(int_assoc, 5, 107)
  `RUN(int_int, 5, 7)
  `RUN(hnd_assoc_queue, 105, 107)
end endmodule
