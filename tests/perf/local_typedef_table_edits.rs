//! IEEE 1800-2023 §6.18, §8.25: a `typedef` in a method body runs with the
//! method. Naming the type it named the last time leaves the design's type
//! tables alone, and with them everything that is kept from them; naming
//! another type changes them. `Simulator::type_table_edits()` counts the
//! changes.

fn run(src: &str) -> (Vec<String>, u64) {
    let sim = xezim::simulate(src, 100_000).expect("simulate failed");
    let lines = sim.output.iter().map(|o| o.message.clone());
    let lines = lines.filter(|l| l.starts_with("T|")).collect();
    (lines, sim.type_table_edits())
}

/// `rounds` calls of a method that declares a class type, a vector, a vector
/// sized by a parameter of its class, and two built-in types.
fn repeated(rounds: usize) -> String {
    format!(
        r#"
class item;
  int v = 5;
endclass
class user #(int W = 6);
  function int run(int k);
    typedef item item_t;
    typedef logic [7:0] byte_t;
    typedef logic signed [W-1:0] word_t;
    typedef shortint half_t;
    typedef string name_t;
    item_t i;
    byte_t b;
    word_t w;
    half_t h;
    name_t n;
    i = new;
    b = byte_t'(k - 3);
    w = word_t'(k * 11);
    h = half_t'(k - 9);
    n = $sformatf("%0d", k);
    return i.v + b + w + h + n.len();
  endfunction
endclass
module top;
  user u = new;
  int sum;
  initial begin
    for (int k = 0; k < {rounds}; k++) sum += u.run(k);
    $display("T|%0d", sum);
  end
endmodule
"#
    )
}

#[test]
fn the_same_local_types_edit_the_tables_once() {
    let (lines, few) = run(&repeated(2));
    assert_eq!(lines, ["T|131585"]);
    let (lines, many) = run(&repeated(60));
    assert_eq!(lines, ["T|595692"]);
    assert_eq!(few, many, "edits grew with the number of calls");
}

/// Calls to two methods alternate; each declares `name_t` as its own type.
fn alternating(classes: &str, a: &str, b: &str) -> Vec<String> {
    let (lines, _) = run(&format!(
        r#"
{classes}
module top;
  {a} a = new;
  {b} b = new;
  initial repeat (3) begin
    $display("T|%s", a.run());
    $display("T|%s", a.run());
    $display("T|%s", b.run());
  end
endmodule
"#
    ));
    lines
}

fn check(classes: &str, a: &str, b: &str, from_a: &str, from_b: &str) {
    let round = [from_a, from_a, from_b].repeat(3);
    let expected: Vec<_> = round.iter().map(|l| format!("T|{l}")).collect();
    assert_eq!(alternating(classes, a, b), expected, "{a}, {b}");
}

/// The width comes from the value parameter of each specialization.
#[test]
fn two_specializations_size_one_local_type() {
    let class = r#"
class sized #(int W = 4);
  function string run();
    typedef logic [W-1:0] name_t;
    name_t x;
    x = '1;
    return $sformatf("%0d %0d", $bits(name_t), x);
  endfunction
endclass"#;
    check(class, "sized #(5)", "sized #(11)", "5 31", "11 2047");
}

/// Two classes give one name to types of other widths, signs and kinds.
#[test]
fn two_classes_share_a_local_type_name() {
    let class = |name: &str, ty: &str, body: &str| {
        format!(
            "class {name}; function string run(); typedef {ty} name_t; name_t x; {body} endfunction endclass\n"
        )
    };
    let show = "x = -3; return $sformatf(\"%0d %0d\", $bits(name_t), x);";
    let a = class("a_c", "logic [4:0]", show);
    let b = class("b_c", "logic signed [4:0]", show);
    check(&(a.clone() + &b), "a_c", "b_c", "5 29", "5 -3");
    let b = class("b_c", "shortint", show);
    check(&(a.clone() + &b), "a_c", "b_c", "5 29", "16 -3");
    let b = class("b_c", "string", "x = \"abc\"; return {x, \"d\"};");
    check(&(a + &b), "a_c", "b_c", "5 29", "abcd");
    let items = "class one; int v = 7; function string nm(); return \"one\"; endfunction endclass
class two; logic [3:0] v = 9; function string nm(); return \"two\"; endfunction endclass\n";
    let show = "x = new; return $sformatf(\"%s %0d %0d\", x.nm(), x.v, $bits(x.v));";
    let a = class("a_c", "one", show);
    let b = class("b_c", "two", show);
    check(
        &(items.to_string() + &a + &b),
        "a_c",
        "b_c",
        "one 7 32",
        "two 9 4",
    );
}

/// §8.25: one class name with other parameter values is another type.
#[test]
fn a_local_type_names_two_specializations() {
    let classes = "class box #(int N = 1); int v = N * 10; endclass
class a_c; function string run(); typedef box #(3) name_t; name_t x; x = new; return $sformatf(\"%0d\", x.v); endfunction endclass
class b_c; function string run(); typedef box #(8) name_t; name_t x; x = new; return $sformatf(\"%0d\", x.v); endfunction endclass";
    check(classes, "a_c", "b_c", "30", "80");
}

/// §23.9: a local type hides one of the compilation unit, which has the same
/// type in one method and another in the next.
#[test]
fn a_local_type_hides_an_outer_one() {
    let class = |name: &str, ty: &str| {
        format!(
            "class {name}; function string run(); typedef {ty} name_t; name_t x; x = '1; return $sformatf(\"%0d %0d\", $bits(name_t), x); endfunction endclass\n"
        )
    };
    let outer = "typedef logic [15:0] name_t;\n".to_string();
    let classes = outer + &class("a_c", "logic [15:0]") + &class("b_c", "logic [2:0]");
    check(&classes, "a_c", "b_c", "16 65535", "3 7");
}

/// §6.19: each run of a local enum declares its constants again, which another
/// method's enum may have given other values.
#[test]
fn a_local_enum_declares_its_constants_every_time() {
    let class = |name: &str, first: u32| {
        format!(
            "class {name}; function string run(); typedef enum logic [3:0] {{ LOW = {first}, HIGH }} name_t; name_t x; x = HIGH; return $sformatf(\"%s %0d %0d\", x.name(), x, LOW); endfunction endclass\n"
        )
    };
    let classes = class("a_c", 1) + &class("b_c", 6);
    check(&classes, "a_c", "b_c", "HIGH 2 1", "HIGH 7 6");
}

/// §7.4: a local array typedef keeps its dimensions from call to call.
#[test]
fn a_local_array_type_keeps_its_dimensions() {
    let class = |name: &str, n: u32| {
        format!(
            "class {name}; function string run(); typedef int name_t [{n}]; name_t x; x[{n}-1] = {n}; return $sformatf(\"%0d %0d\", $size(x), x[{n}-1]); endfunction endclass\n"
        )
    };
    let classes = class("a_c", 3) + &class("b_c", 5);
    check(&classes, "a_c", "b_c", "3 3", "5 5");
}
