use super::output;

#[test]
fn forked_mailbox_output_3222() {
    let mut got = output(
        r##"
class c;
    mailbox #(int) m = new;
    task run();
        int v = -1;
        fork
            m.get(v);
            #10 m.put(9);
        join
        $display("v = %0d", v);
    endtask
endclass

module top;
    initial begin
        automatic c o = new;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["v = 9"]);
}

#[test]
fn queued_record_interface_3224() {
    let mut got = output(
        r##"
interface ifc;
    logic [3:0] a = 5;
endinterface

class cfg;
    virtual ifc vif;
endclass

module top;
    typedef struct {cfg c;} rec_t;
    ifc u ();
    initial begin
        automatic rec_t r, tmp, q[$];
        r.c = new;
        r.c.vif = u;
        q.push_back(r);
        tmp = q[0];
        if (r.c.vif.a !== 5 || tmp.c.vif.a !== 5) $display("bad record");
        $display("read %0d", q[0].c.vif.a);
        q[0].c.vif.a = 9;
        $display("write %0d", u.a);
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["read 5", "write 9"]);
}

#[test]
fn static_interface_collection_3225() {
    let mut got = output(
        r##"
interface ifc;
    int id = 4;
endinterface

class db #(type T = int);
    static T m[string];
    static function T get(string n); return m[n]; endfunction
endclass

module top;
    ifc u ();
    initial begin
        virtual ifc v;
        db#(virtual ifc)::m["a"] = u;
        v = db#(virtual ifc)::get("a");
        if (v == null) $display("%0d entry, null", db#(virtual ifc)::m.num());
        else $display("%0d entry, id %0d", db#(virtual ifc)::m.num(), v.id);
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["1 entry, id 4"]);
}

#[test]
fn wide_keys_3229() {
    let mut got = output(
        r##"
class c;
    int a[bit [64:0]];
    function void run();
        bit [64:0] k;
        int s = 0, n = 0;
        foreach (a[i]) begin
            $display("key %h", i);
            s += a[i];
        end
        $display("foreach %0d", s);
        s = 0;
        if (a.first(k)) do begin s += a[k]; n++; end while (n < 5 && a.next(k));
        $display("next %0d in %0d steps", s, n);
    endfunction
endclass

module top;
    initial begin
        automatic c o = new;
        o.a[65'h0_0000_0000_0000_0005] = 3;
        o.a[65'h1_0000_0000_0000_0005] = 7;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "foreach 10",
            "key 00000000000000005",
            "key 10000000000000005",
            "next 10 in 2 steps"
        ]
    );
}

#[test]
fn unsigned_keys_3229() {
    let mut got = output(
        r##"
class c;
    int a[bit [63:0]];
    function void run();
        bit [63:0] k;
        int s = 0, n = 0;
        foreach (a[i]) begin
            $display("key %h", i);
            s += a[i];
        end
        $display("foreach %0d", s);
        s = 0;
        if (a.first(k)) do begin s += a[k]; n++; end while (n < 5 && a.next(k));
        $display("next %0d in %0d steps", s, n);
    endfunction
endclass

module top;
    initial begin
        automatic c o = new;
        o.a[64'h5] = 3;
        o.a[64'h8000000000000005] = 7;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "foreach 10",
            "key 0000000000000005",
            "key 8000000000000005",
            "next 10 in 2 steps"
        ]
    );
}
