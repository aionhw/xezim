//! §6.16, §7.2, §11.4.12.2, §21.2.1.7: a `string` member of an unpacked
//! struct held in a class property (`h.p.name`, `this.p.name`, a bare
//! `p.name` in a method; static, inherited, package-typed, nested, and typed
//! by a class type parameter) is a string: `%s` prints its characters instead
//! of the 1024-bit cell padded with blanks, a concatenation joins text, the
//! relational operators compare text, `$swrite` and bare display arguments
//! print text, and `p.name[i]` reads a character (#1766). Expected values are
//! the reference simulator's.

#[test]
fn string_member_of_struct_class_property_is_text() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let sim = xezim::simulate(include_str!("class_struct_prop_string_member_text.sv"), 100)
        .expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    let expected = [
        "T|handle [abc] [abc] [   abc]",
        "T|methods [abc] [abc|nested] [stat] [pkg]",
        "T|inherited [abc] param [par] [par] 114",
        "T|chain [abc] [nested]",
        "T|join abcbtg abc-nested",
        "T|compare 1 1 1",
        "T|char 98 115 3",
        "T|sformat [abc] swrite [abc]",
        "T|module_swrite [abc]",
        "T|bare_args [abc]",
    ];
    assert_eq!(lines, expected);
}
