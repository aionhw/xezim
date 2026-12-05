// §6.16, §7.2, §11.4.12.2, §21.2.1.7: a `string` member of an unpacked struct
// held in a class property is a string wherever it is named: `%s` prints its
// characters, a concatenation joins text, relational operators compare text,
// and a select reads a character. Expected values are the reference
// simulator's.
package pk;
  typedef struct { int id; string name; } prec_t;
endpackage

module top;
  typedef struct { string name; int id; } rec_t;
  typedef struct { rec_t in; string tag; } outer_t;

  class box;
    rec_t p;
    rec_t other;
    outer_t o;
    pk::prec_t pp;
    static rec_t sp;
    function void init();
      p.name = "abc"; p.id = 1;
      other.name = "b";
      o.in.name = "nested"; o.tag = "tg";
      pp.name = "pkg";
      sp.name = "stat";
    endfunction
    function string text_bare();   return $sformatf("[%s]", p.name);      endfunction
    function string text_this();   return $sformatf("[%s|%s]", this.p.name, this.o.in.name); endfunction
    function string text_static(); return $sformatf("[%s]", sp.name);     endfunction
    function string text_pkg();    return $sformatf("[%s]", pp.name);     endfunction
    function string joined();      return {p.name, other.name, o.tag};    endfunction
    function bit    longer();      return other.name > p.name;            endfunction
    function byte   second();      return p.name[1];                      endfunction
    function byte   nested_char(); return o.in.name[2];                   endfunction
    function string via_sformat(); string s; $sformat(s, "[%s]", p.name); return s; endfunction
    function string via_swrite();  string s; $swrite(s, "[", p.name, "]"); return s; endfunction
  endclass

  class sub extends box;
    function string text_inherited(); return $sformatf("[%s]", p.name); endfunction
  endclass

  class holder #(type T = rec_t);
    T p;
    function string text(); return $sformatf("[%s]", p.name); endfunction
  endclass

  class wrap;
    box b;
  endclass

  box h;
  sub s;
  holder#(rec_t) hh;
  wrap w;
  string t;

  initial begin
    h = new; h.init();
    s = new; s.init();
    hh = new; hh.p.name = "par";
    w = new; w.b = h;
    $display("T|handle [%s] [%0s] [%6s]", h.p.name, h.p.name, h.p.name);
    $display("T|methods %s %s %s %s", h.text_bare(), h.text_this(), h.text_static(), h.text_pkg());
    $display("T|inherited %s param %s [%s] %0d", s.text_inherited(), hh.text(), hh.p.name, hh.p.name[2]);
    $display("T|chain [%s] [%s]", w.b.p.name, w.b.o.in.name);
    $display("T|join %s %s", h.joined(), {h.p.name, "-", h.o.in.name});
    $display("T|compare %0d %0d %0d", h.longer(), h.p.name < h.other.name, h.p.name == "abc");
    $display("T|char %0d %0d %0d", h.second(), h.nested_char(), h.p.name.len());
    $display("T|sformat %s swrite %s", h.via_sformat(), h.via_swrite());
    $swrite(t, "[", h.p.name, "]");
    $display("T|module_swrite %s", t);
    $display("T|bare_args [", h.p.name, "]");
    $finish;
  end
endmodule
