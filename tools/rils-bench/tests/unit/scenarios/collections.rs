use super::{Case, benchmark};

#[test]
fn extended_collection_benchmarks_match_rust() {
    for case in [
        Case::HashMapStrings,
        Case::BTreeMapInts,
        Case::BTreeMapStrings,
        Case::BTreeSetInts,
        Case::VecDequeOps,
        Case::BinaryHeapOps,
    ] {
        let bench = benchmark(200, case).expect("build collection benchmark");
        bench.run().expect("run collection benchmark");
    }
}
