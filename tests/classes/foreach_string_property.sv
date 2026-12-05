// foreach over a string class property iterates its characters, 0 to len-1 (IEEE 1800-2023 12.7.3, 6.16),
// as it does for a plain string variable.  PASS/FAIL per check.
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
module top;
  class C;
    string s;
    string e;
    string sq[$];
    static string st = "stat";
    function new(); s = "hello"; e = ""; sq.push_back("ab"); sq.push_back("cde"); sq.push_back("f"); endfunction
    function int cnt_bare();   int n = 0; foreach (s[i]) n++;             return n; endfunction
    function int cnt_this();   int n = 0; foreach (this.s[i]) n++;        return n; endfunction
    function int cnt_other(C o); int n = 0; foreach (o.s[i]) n++;         return n; endfunction
    function int sum_this();   int n = 0; foreach (this.s[i]) n += i;       return n; endfunction
    function int sum_other(C o); int n = 0; foreach (o.s[i]) n += i;      return n; endfunction
    function int cnt_static(); int n = 0; foreach (st[i]) n++;            return n; endfunction
    function int cnt_empty();  int n = 0; foreach (this.e[i]) n++;        return n; endfunction
    function int cnt_queue();  int n = 0; foreach (this.sq[i]) n++;       return n; endfunction
    function int cnt_break();  int n = 0; foreach (this.s[i]) begin if (i == 2) break; n++; end return n; endfunction
    function int cnt_continue(); int n = 0; foreach (this.s[i]) begin if (i == 2) continue; n++; end return n; endfunction
    task slow_bare(output int n);   n = 0; foreach (s[i]) begin #1; n++; end endtask
    task slow_this(output int n);   n = 0; foreach (this.s[i]) begin #1; n++; end endtask
    task slow_other(C o, output int n); n = 0; foreach (o.s[i]) begin #1; n++; end endtask
  endclass
  class D extends C; endclass
  class H; C c; C ca[2]; function new(); c = new; ca[0] = new; ca[1] = new; endfunction endclass
  C h, h2; D d; H hh; C ha[2]; C hq[$]; C hm[string];
  int n, sum, last;
  string ms = "hello";
  initial begin
    h = new; h2 = new; d = new; hh = new; ha[0] = new; ha[1] = new; hq.push_back(h2); hm["a"] = h2;
    n = 0; foreach (h.s[i]) n++;                                 `CK("module_count", n == 5)
    sum = 0; foreach (h.s[i]) sum += i;                          `CK("module_index_sum", sum == 10)
    n = 0; foreach (ms[i]) n++;                                  `CK("plain_string_control", n == 5)
    last = -1; foreach (h.s[i]) last = i;                        `CK("last_index", last == 4)
    n = 0; foreach (h.e[i]) n++;                                 `CK("empty", n == 0)
    n = 0; foreach (h.sq[i]) n++;                                `CK("queue_elements_not_chars", n == 3)
    n = 0; foreach (d.s[i]) n++;                                 `CK("inherited", n == 5)
    n = 0; foreach (hh.c.s[i]) n++;                              `CK("handle_chain", n == 5)
    n = 0; foreach (ha[1].s[i]) n++;                             `CK("array_of_handles", n == 5)
    n = 0; foreach (C::st[i]) n++;                               `CK("static_scoped", n == 4)
    n = 0; foreach (hq[0].s[i]) n++;                             `CK("queue_of_handles", n == 5)
    n = 0; foreach (hm["a"].s[i]) n++;                           `CK("assoc_of_handles", n == 5)
    n = 0; foreach (hh.ca[1].s[i]) n++;                          `CK("member_array_of_handles", n == 5)
    n = 0; foreach (h.s[i]) foreach (h2.s[j]) n++;               `CK("nested", n == 25)
    n = 0; foreach (h.s[i]) begin if (i == 3) break; n++; end    `CK("module_break", n == 3)
    n = 0; foreach (h.s[i]) begin if (i == 3) continue; n++; end `CK("module_continue", n == 4)
    n = 0; foreach (h.s[i]) begin #1; n++; end                   `CK("delay_in_body", n == 5)
    n = 0; foreach (ms[i]) begin #1; n++; end                    `CK("plain_string_delay_in_body", n == 5)
    sum = 0; foreach (h.s[i]) begin #1; sum += i; end                `CK("delay_in_body_index_sum", sum == 10)
    h.s = "ab"; n = 0; foreach (h.s[i]) n++;                     `CK("after_write", n == 2)
    h.s = "hello";
    `CK("m_bare",     h.cnt_bare() == 5)
    `CK("m_this",     h.cnt_this() == 5)
    `CK("m_other",    h.cnt_other(h2) == 5)
    `CK("m_sum_this", h.sum_this() == 10)
    `CK("m_sum_other", h.sum_other(h2) == 10)
    `CK("m_static",   h.cnt_static() == 4)
    `CK("m_empty",    h.cnt_empty() == 0)
    `CK("m_queue",    h.cnt_queue() == 3)
    `CK("m_break",    h.cnt_break() == 2)
    `CK("m_continue", h.cnt_continue() == 4)
    h.slow_bare(n);        `CK("task_delay_bare", n == 5)
    h.slow_this(n);        `CK("task_delay_this", n == 5)
    h.slow_other(h2, n);   `CK("task_delay_other", n == 5)
    $finish;
  end
endmodule
