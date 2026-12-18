//! IEEE 1800-2017 §13.4, §7.4.2, §7.6: a function whose return type is a
//! multi-dimensional fixed unpacked array (`typedef int arr_t [2][3];`)
//! returns every element, to a procedural and to a continuous assignment.
//! Only a one-dimensional return was handed over; the caller of a 2-D one
//! read all zeros.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn two_dimensional_return_reaches_the_caller() {
    let got = lines(
        r#"
module t;
  typedef int arr_t [2][3];
  typedef int a1_t [3];
  typedef bit [7:0] cube_t [2][2][2];
  function automatic arr_t f(input int s);
    arr_t a;
    for (int r = 0; r < 2; r++)
      for (int i = 0; i < 3; i++)
        a[r][i] = s + r*10 + i;
    return a;
  endfunction
  function automatic a1_t h(input int s);
    a1_t a;
    for (int i = 0; i < 3; i++) a[i] = s + i;
    return a;
  endfunction
  function automatic cube_t c(input int s);
    cube_t x;
    foreach (x[i, j, k]) x[i][j][k] = 8'(s + 4*i + 2*j + k);
    return x;
  endfunction
  arr_t A, B;
  a1_t D;
  cube_t K;
  assign A = f(100);
  initial begin
    B = f(200);
    D = h(300);
    K = c(16);
    #1;
    $display("T|A[1][2]=%0d A[0][1]=%0d B[1][2]=%0d D[2]=%0d", A[1][2], A[0][1], B[1][2], D[2]);
    $display("T|B=%p", B);
    $display("T|K[1][0][1]=%0d K[0][1][1]=%0d", K[1][0][1], K[0][1][1]);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "T|A[1][2]=112 A[0][1]=101 B[1][2]=212 D[2]=302",
            "T|B='{'{200, 201, 202}, '{210, 211, 212}}",
            "T|K[1][0][1]=21 K[0][1][1]=19",
        ]
    );
}
