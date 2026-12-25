//! IEEE 1800-2017 §10.10: in an unpacked array concatenation whose target's
//! elements are themselves arrays (`int q[$][$]`), an item of the element type
//! (a row variable or a typed assignment pattern) is one element of the target,
//! and an array of rows contributes its rows. xezim spread such items into
//! element values and every row came out empty.

use xezim::simulate;

fn messages(body: &str) -> Vec<String> {
    let src = format!(
        "module top; typedef int row_t[$]; row_t q[$], a[$], b[$]; row_t r1; int r2[$];\n\
         initial begin r1 = {{32'd7, 32'd8}}; r2 = {{32'd9}};\n{body}\nend endmodule"
    );
    let sim = simulate(&src, 100).unwrap_or_else(|e| panic!("{e}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn row_variables_and_typed_patterns_are_rows_of_a_queue_of_queues() {
    assert_eq!(
        messages(
            "q = {r1, r2}; $display(\"%p\", q);
             q = {r1}; $display(\"%p\", q);
             q = {row_t'{1, 2}, row_t'{3, 4, 5}}; $display(\"%p\", q);
             q = {row_t'{1, 2}, r2}; $display(\"%p\", q);"
        ),
        [
            "'{'{7, 8}, '{9}}",
            "'{'{7, 8}}",
            "'{'{1, 2}, '{3, 4, 5}}",
            "'{'{1, 2}, '{9}}",
        ]
    );
}

#[test]
fn an_array_of_rows_contributes_its_rows() {
    assert_eq!(
        messages(
            "a = '{'{1, 2}, '{3}}; b = '{'{4}, '{5, 6}};
             q = {a, b}; $display(\"%p\", q);
             q = {a, r1}; $display(\"%p\", q);
             q = {q, r2}; $display(\"%p\", q);
             q[3].push_back(10); $display(\"%p\", q);"
        ),
        [
            "'{'{1, 2}, '{3}, '{4}, '{5, 6}}",
            "'{'{1, 2}, '{3}, '{7, 8}}",
            "'{'{1, 2}, '{3}, '{7, 8}, '{9}}",
            "'{'{1, 2}, '{3}, '{7, 8}, '{9, 10}}",
        ]
    );
}
