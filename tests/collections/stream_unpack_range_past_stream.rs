//! IEEE 1800-2023 §11.4.14.3, §11.4.14.4: a `with [range]` unpack target
//! whose range runs past the end of the stream (its length read from the
//! stream itself) is an error. The array is grown only to the elements the
//! stream fills, with a warning: grown to the range as written, a length taken
//! from the wrong bits sized the array to gigabytes and aborted the run.
//! The second unpack fits its stream and writes the range as usual.
#[test]
fn unpack_range_past_the_stream_is_bounded() {
    let sim = xezim::simulate(include_str!("stream_unpack_range_past_stream.sv"), 100)
        .expect("simulate unpack range past the stream");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.trim())
        .filter(|s| s.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "T|len 1000000 size 2 d0 aa d1 bb",
            "T|len 2 size 2 d0 cc d1 dd",
        ]
    );
    assert!(
        sim.warned_system_task_names()
            .iter()
            .any(|n| n == "stream-unpack-range"),
        "{:?}",
        sim.warned_system_task_names()
    );
}
