use std::{
    collections::BTreeMap,
    hint::black_box,
    process::ExitCode,
    time::{Duration, Instant},
};

use clap::Parser;
use serde::Serialize;

use crate::{
    args::{Args, Scenario},
    metrics::{AllocationMetrics, TrackingAllocator, begin_measurement, finish_measurement},
    process_memory,
    scenarios::{self, StorageMetrics},
};

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

const SCHEMA_VERSION: u32 = 2;

#[derive(Serialize)]
struct ScenarioCatalog {
    schema_version: u32,
    scenarios: Vec<crate::args::ScenarioDescriptor>,
}

#[derive(Serialize)]
struct BenchmarkOutput<'a> {
    schema_version: u32,
    scenario: &'a str,
    case: &'a str,
    integer_type: Option<&'a str>,
    float_type: Option<&'a str>,
    storage: Option<&'a StorageMetrics>,
    image_bytes: Option<usize>,
    work: usize,
    warmups: usize,
    samples: usize,
    min_ns: u128,
    median_ns: u128,
    p95_ns: u128,
    max_ns: u128,
    mean_ns: u128,
    median_allocations: u64,
    median_allocated_bytes: u64,
    median_deallocated_bytes: u64,
    median_peak_live_bytes: u64,
    rss_bytes: Option<u64>,
    peak_rss_bytes: Option<u64>,
    phases: Option<BTreeMap<String, u128>>,
}

pub(crate) fn run() -> ExitCode {
    let args = Args::parse();
    if args.list_scenarios {
        let catalog = ScenarioCatalog {
            schema_version: SCHEMA_VERSION,
            scenarios: Scenario::all_descriptors(),
        };
        match serde_json::to_string_pretty(&catalog) {
            Ok(json) => {
                println!("{json}");
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                eprintln!("failed to serialize scenario catalog: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(path) = &args.write_cold_start_image {
        return match scenarios::write_cold_start_image(path) {
            Ok(bytes) => {
                println!(
                    "{{\"path\":{},\"image_bytes\":{bytes}}}",
                    serde_json::json!(path)
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("failed to write cold-start image: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if args.iterations == 0 {
        eprintln!("--iterations must be greater than zero");
        return ExitCode::FAILURE;
    }
    if args.work == 0 {
        eprintln!("--work must be greater than zero");
        return ExitCode::FAILURE;
    }
    let benchmark = match scenarios::build(&args) {
        Ok(benchmark) => benchmark,
        Err(error) => {
            eprintln!("failed to prepare benchmark: {error}");
            return ExitCode::FAILURE;
        }
    };
    for _ in 0..args.warmups {
        if let Err(error) = benchmark.run_sample() {
            eprintln!("benchmark warm-up failed: {error}");
            return ExitCode::FAILURE;
        }
    }

    let mut samples = Vec::with_capacity(args.iterations);
    for _ in 0..args.iterations {
        let measurement = begin_measurement();
        let started = Instant::now();
        let phases = match benchmark.run_sample() {
            Ok(phases) => phases,
            Err(error) => {
                eprintln!("benchmark execution failed: {error}");
                return ExitCode::FAILURE;
            }
        };
        samples.push(Sample {
            elapsed: started.elapsed(),
            allocations: finish_measurement(measurement),
            phases,
        });
    }
    let memory = process_memory::current();
    black_box(&samples);
    if let Err(error) = print_result(&benchmark, args.work, args.warmups, &samples, memory) {
        eprintln!("failed to serialize benchmark result: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct Sample {
    elapsed: Duration,
    allocations: AllocationMetrics,
    phases: Option<BTreeMap<String, u128>>,
}

fn print_result(
    benchmark: &scenarios::Benchmark,
    work: usize,
    warmups: usize,
    samples: &[Sample],
    memory: process_memory::ProcessMemory,
) -> Result<(), serde_json::Error> {
    let mut elapsed = samples
        .iter()
        .map(|sample| sample.elapsed.as_nanos())
        .collect::<Vec<_>>();
    elapsed.sort_unstable();
    let min_ns = elapsed[0];
    let median_ns = elapsed[elapsed.len() / 2];
    let p95_ns = elapsed[((elapsed.len() * 95).div_ceil(100)).saturating_sub(1)];
    let max_ns = *elapsed.last().expect("samples is non-empty");
    let total_ns: u128 = elapsed.iter().copied().sum();
    let mean_ns = total_ns / (elapsed.len() as u128);

    let output = BenchmarkOutput {
        schema_version: SCHEMA_VERSION,
        scenario: benchmark.name,
        case: &benchmark.case,
        integer_type: benchmark.integer_type,
        float_type: benchmark.float_type,
        storage: benchmark.storage.as_ref(),
        image_bytes: benchmark.image_bytes,
        work,
        warmups,
        samples: samples.len(),
        min_ns,
        median_ns,
        p95_ns,
        max_ns,
        mean_ns,
        median_allocations: median_metric(samples, |metrics| metrics.allocation_count),
        median_allocated_bytes: median_metric(samples, |metrics| metrics.allocated_bytes),
        median_deallocated_bytes: median_metric(samples, |metrics| metrics.deallocated_bytes),
        median_peak_live_bytes: median_metric(samples, |metrics| metrics.peak_live_bytes),
        rss_bytes: memory.rss_bytes,
        peak_rss_bytes: memory.peak_rss_bytes,
        phases: median_phases(samples),
    };
    println!("{}", serde_json::to_string(&output)?);
    Ok(())
}

fn median_metric(samples: &[Sample], metric: impl Fn(AllocationMetrics) -> u64) -> u64 {
    let mut values = samples
        .iter()
        .map(|sample| metric(sample.allocations))
        .collect::<Vec<_>>();
    values.sort_unstable();
    values[values.len() / 2]
}

fn median_phases(samples: &[Sample]) -> Option<BTreeMap<String, u128>> {
    let mut grouped: BTreeMap<String, Vec<u128>> = BTreeMap::new();
    for sample in samples {
        let Some(phases) = &sample.phases else {
            continue;
        };
        for (name, &value) in phases {
            grouped.entry(name.clone()).or_default().push(value);
        }
    }
    if grouped.is_empty() {
        return None;
    }
    Some(
        grouped
            .into_iter()
            .map(|(name, mut values)| {
                values.sort_unstable();
                let median = values[values.len() / 2];
                (name, median)
            })
            .collect(),
    )
}
