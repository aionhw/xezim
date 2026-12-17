// §9.4.2.1 / §15.5 (#1717): an event-control EXPRESSION must result in a
// singular type. `@(arr)` naming a WHOLE unpacked array is a compile error
// (reference: "Event expressions must result in a singular type"); only an
// indexed element (`@(arr[i])`) is singular and legal.
module c09singulararr;
  logic [7:0] arr[4];
  initial begin
    @(arr) $display("unreachable");
  end
endmodule