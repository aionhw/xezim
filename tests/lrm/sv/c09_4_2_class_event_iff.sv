// §9.4.2.1 / §15.5 (#1717): an event-control `iff` clause on a CLASS-MEMBER
// event (`@(c.cev iff c.en)`) and on a class property value-change wait
// (`@(c.status iff c.en)`) must gate the trigger on the condition being true
// at the moment the event fires / the value changes. The reference fires both
// once (en=1), once the enable is raised; it does NOT stack/save the event
// while the iff is false.
module c09ev;
  class C;
    event cev;
    bit en = 0;
    int status = 0;
  endclass
  C c = new;
  int cev_cnt = 0;
  int prop_cnt = 0;
  initial begin
    fork @(c.cev iff c.en) begin cev_cnt++; $display("T|9.4.2i|cev fired at %0t en=%0d", $time, c.en); end join_none
    fork @(c.status iff c.en) begin prop_cnt++; $display("T|9.4.2i|prop fired at %0t en=%0d", $time, c.en); end join_none
    #1 c.en = 1;
    #1 -> c.cev;
    #1 c.status = 5;
    #1 $display("T|9.4.2i|cev_cnt=%0d prop_cnt=%0d", cev_cnt, prop_cnt);
  end
endmodule