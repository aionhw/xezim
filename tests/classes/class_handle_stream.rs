//! IEEE 1800-2023 §11.4.14.1, §11.4.14.3: a class handle in a streaming
//! concatenation is streamed as the data members of its object, base class
//! members first and in declaration order, with static properties left out; a
//! handle member streams its own object and a null handle streams nothing. A
//! stream into a class handle unpacks into the same members. The handle value
//! itself was streamed (one 32-bit word). Expected values are the reference
//! simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("class_handle_stream.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|object",
    "T|PASS|object, bytes reversed",
    "T|PASS|object, bits reversed",
    "T|PASS|null handle member",
    "T|PASS|handle member",
    "T|PASS|object without members",
    "T|PASS|null handle",
    "T|PASS|type-parameter member",
    "T|PASS|unpack",
    "T|PASS|unpack, bytes reversed",
    "T|PASS|pack after unpack",
    "T|SUMMARY|0",
];

#[test]
fn class_handle_stream_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_handle_stream_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
