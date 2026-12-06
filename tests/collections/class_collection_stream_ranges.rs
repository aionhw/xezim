//! IEEE 1800-2023 §11.4.14.4, §7.5, §7.10, §8.4: a slice or `with [range]` of
//! a collection property streamed through a handle (`o.q[1:2]`,
//! `o.d with [1:2]`, `o.f[1:2]`) packs the selected elements of the object's
//! collection; they streamed as zeros once class collections moved into the
//! object's collection slots. Expected values are the reference simulator's.
#[test]
fn class_collection_stream_ranges() {
    let sim = xezim::simulate(include_str!("class_collection_stream_ranges.sv"), 100)
        .expect("simulate class collection stream ranges");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.trim())
        .filter(|s| s.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "T|q slice 2233",
            "T|q with 1122",
            "T|d single 66",
            "T|d with 5566",
            "T|f slice 8899",
            "T|fd slice 0203",
            "T|d rev 66554400",
            "T|unpack q 2 be ef",
            "T|unpack d 3 03",
            "T|unpack f 00 0a 0b",
        ]
    );
}
