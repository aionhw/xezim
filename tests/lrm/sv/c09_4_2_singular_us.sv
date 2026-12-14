// §9.4.2.1 / §15.5 (#1717): `@(us)` naming a WHOLE non-packed struct
// (an unpacked aggregate, not a singular value) is a compile error, matching
// the reference simulator. Only a packed struct (`@(ps)`) or a selected
// member (`@(us.v)`) are singular.
module c09singularus;
  typedef struct { logic [7:0] v; } tut;
  tut us;
  initial begin
    @(us) $display("unreachable");
  end
endmodule