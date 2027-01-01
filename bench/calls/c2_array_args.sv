// Functions over arrays: an automatic package function that takes array
// formals (by value, output and ref), allocates local dynamic arrays with
// new[] and rotates a small symmetric matrix to diagonal form, and one that
// steps a vector through those modes. 2000 calls of each.
package c2_lin;
  function automatic void modes(input real g[][], output real rate[], ref real shape[][]);
    int n;
    real m [][];
    real t, c, s, x, y, theta;
    n = g.size();
    m = new[n];
    shape = new[n];
    rate = new[n];
    for (int i = 0; i < n; i++) begin
      m[i] = new[n];
      shape[i] = new[n];
      for (int k = 0; k < n; k++) begin
        m[i][k] = g[i][k];
        shape[i][k] = (i == k) ? 1.0 : 0.0;
      end
    end
    for (int sweep = 0; sweep < 6; sweep++)
      for (int p = 0; p < n - 1; p++)
        for (int q = p + 1; q < n; q++)
          if (m[p][q] != 0.0) begin
            theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            t = (theta >= 0.0 ? 1.0 : -1.0) / ((theta < 0.0 ? -theta : theta) + $sqrt(theta * theta + 1.0));
            c = 1.0 / $sqrt(t * t + 1.0);
            s = t * c;
            for (int k = 0; k < n; k++) begin
              x = m[k][p]; y = m[k][q];
              m[k][p] = c * x - s * y; m[k][q] = s * x + c * y;
            end
            for (int k = 0; k < n; k++) begin
              x = m[p][k]; y = m[q][k];
              m[p][k] = c * x - s * y; m[q][k] = s * x + c * y;
            end
            for (int k = 0; k < n; k++) begin
              x = shape[k][p]; y = shape[k][q];
              shape[k][p] = c * x - s * y; shape[k][q] = s * x + c * y;
            end
          end
    for (int i = 0; i < n; i++) rate[i] = m[i][i];
  endfunction

  function automatic void step(input real rate[], input real shape[][], input real h, inout real v[]);
    int n;
    real y [];
    n = v.size();
    y = new[n];
    for (int i = 0; i < n; i++) begin
      y[i] = 0.0;
      for (int k = 0; k < n; k++) y[i] = y[i] + shape[k][i] * v[k];
      y[i] = y[i] * $exp(-rate[i] * h);
    end
    for (int k = 0; k < n; k++) begin
      v[k] = 0.0;
      for (int i = 0; i < n; i++) v[k] = v[k] + shape[k][i] * y[i];
    end
  endfunction
endpackage

module top;
  import c2_lin::*;
  real g [][];
  real rate [];
  real shape [][];
  real v [];
  real acc;
  initial begin
    g = new[3];
    foreach (g[i]) g[i] = new[3];
    g[0] = '{3.0, -1.0, -2.0};
    g[1] = '{-1.0, 1.0, 0.0};
    g[2] = '{-2.0, 0.0, 2.5};
    v = '{1.0, 0.5, 0.25};
    acc = 0.0;
    for (int n = 0; n < 2000; n++) begin
      g[0][0] = 3.0 + (n % 7) * 0.125;
      modes(g, rate, shape);
      step(rate, shape, 0.01, v);
      acc = acc + rate[0] + v[2];
      v[0] = v[0] + 0.5;
    end
    $display("RESULT %.12g %.12g %.12g", acc, rate[2], v[1]);
  end
endmodule
