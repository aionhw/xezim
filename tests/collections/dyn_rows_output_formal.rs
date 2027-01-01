//! IEEE 1800-2023 §13.5.2: an `output` or `inout` argument is copied to the
//! actual when the subroutine returns, and for an array that is the whole
//! array: a dynamic array of dynamic arrays (or of queues), at any depth,
//! comes back with each row's own size and elements. An `output real s[][]`
//! came back with the right number of rows and every row empty; so did
//! `inout`, a task's output, a method's output and a three-level array.
use xezim::simulate;

fn shown(src: &str, prefixes: &[&str]) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| prefixes.iter().any(|p| m.starts_with(p)))
        .collect()
}

/// The reported form: a function filling an `output real s[][]`.
#[test]
fn output_real_rows_come_back() {
    let src = r#"module t;
  function automatic void fill(output real s[][]);
    s = new[2]; s[0] = new[2]; s[1] = new[2];
    s[0][0] = 1.5; s[0][1] = 2.5; s[1][0] = 3.5; s[1][1] = 4.5;
  endfunction
  real a [][];
  initial begin
    fill(a);
    $display("A %0d %0d %0d %g %g %g %g", a.size(), a[0].size(), a[1].size(),
             a[0][0], a[0][1], a[1][0], a[1][1]);
  end
endmodule
"#;
    assert_eq!(shown(src, &["A "]), ["A 2 2 2 1.5 2.5 3.5 4.5"]);
}

/// `inout` (copied in and back), a task output, three levels, queue rows,
/// string rows, and a method of a class.
#[test]
fn every_direction_and_depth() {
    let src = r#"class C;
  function void get(output int s[][]);
    s = new[2]; s[0] = '{5}; s[1] = '{6, 7};
  endfunction
endclass
module t;
  function automatic void fill(output real s[][]);
    s = new[2]; s[0] = new[2]; s[1] = new[3];
    s[0][0] = 1.5; s[0][1] = 2.5; s[1][0] = 3.5; s[1][1] = 4.5; s[1][2] = 5.5;
  endfunction
  function automatic void bump(inout real s[][]);
    foreach (s[i]) foreach (s[i][j]) s[i][j] += 10;
    s[1] = new[4](s[1]); s[1][3] = 99;
  endfunction
  task automatic tfill(output int s[][]);
    #1 s = new[2]; s[0] = '{1, 2}; s[1] = '{3};
  endtask
  function automatic void f3(output int s[][][]);
    s = new[2];
    foreach (s[i]) begin
      s[i] = new[2];
      foreach (s[i][j]) begin
        s[i][j] = new[2];
        foreach (s[i][j][k]) s[i][j][k] = i * 100 + j * 10 + k;
      end
    end
  endfunction
  function automatic void fq(output int q[$][]);
    int r[];
    r = '{7, 8}; q.push_back(r); r = '{9}; q.push_back(r);
  endfunction
  function automatic void fs(output string s[][]);
    s = new[1]; s[0] = '{"ab", "cd"};
  endfunction
  real a [][];
  int b [][];
  int c3 [][][];
  int q [$][];
  string ss [][];
  int m [][];
  C c;
  initial begin
    fill(a);
    $display("O %0d %0d %0d %g %g %g", a.size(), a[0].size(), a[1].size(), a[0][1], a[1][0], a[1][2]);
    bump(a);
    $display("I %0d %0d %0d %g %g %g %g", a.size(), a[0].size(), a[1].size(), a[0][0], a[1][0], a[1][2], a[1][3]);
    tfill(b);
    $display("T %p", b);
    f3(c3);
    $display("D %p", c3);
    fq(q);
    $display("Q %p", q);
    fs(ss);
    $display("S %p", ss);
    c = new;
    c.get(m);
    $display("M %p", m);
  end
endmodule
"#;
    assert_eq!(
        shown(src, &["O ", "I ", "T ", "D ", "Q ", "S ", "M "]),
        [
            "O 2 2 3 2.5 3.5 5.5",
            "I 2 2 4 11.5 13.5 15.5 99",
            "T '{'{1, 2}, '{3}}",
            "D '{'{'{0, 1}, '{10, 11}}, '{'{100, 101}, '{110, 111}}}",
            "Q '{'{7, 8}, '{9}}",
            "S '{'{\"ab\", \"cd\"}}",
            "M '{'{5}, '{6, 7}}",
        ]
    );
}

/// The actual's old rows are replaced, not merged into; a row the callee
/// never allocated comes back empty; a fixed-size actual of dynamic rows
/// takes each row whole.
#[test]
fn rows_replace_the_actuals() {
    let src = r#"module t;
  function automatic void two(output int s[][]);
    s = new[2]; s[0] = '{1, 2}; s[1] = '{3};
  endfunction
  function automatic void gap(output int s[][]);
    s = new[2]; s[1] = '{4};
  endfunction
  function automatic void rows(output int s[][]);
    s = new[2]; s[0] = '{8, 9}; s[1] = '{10};
  endfunction
  int st [][];
  int g [][];
  int fx [2][];
  initial begin
    st = new[3];
    foreach (st[i]) st[i] = '{100, 200, 300};
    two(st);
    $display("R %0d %0d %0d %p", st.size(), st[0].size(), st[1].size(), st);
    gap(g);
    $display("G %0d %0d %0d %0d", g.size(), g[0].size(), g[1].size(), g[1][0]);
    rows(fx);
    $display("F %p", fx);
  end
endmodule
"#;
    assert_eq!(
        shown(src, &["R ", "G ", "F "]),
        [
            "R 2 2 1 '{'{1, 2}, '{3}}",
            "G 2 0 1 4",
            "F '{'{8, 9}, '{10}}"
        ]
    );
}
