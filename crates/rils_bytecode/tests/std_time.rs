use rils_bytecode::{BytecodeHost, BytecodeModule, StdPermissions, compile};

#[test]
fn std_time_agrees_across_interpreter_vm_and_reloaded_bytecode() {
    let source = r#"
use core::time::Duration as CoreDuration;
use std::collections::HashMap;
use std::time::{self, Duration, Instant, SystemTime, SystemTimeError};

// Duration constructors, Copy, Default, Add, comparisons, Hash, Debug.
let zero = Duration::zero();
let def: Duration = Default::default();
assert!(zero.is_zero());
assert!(zero == def);

let d1 = Duration::new(1u64, 1_500_000_000u32); // normalizes to 2.5s
let d2 = CoreDuration::from_millis(2500u64);
assert!(d1 == d2);
assert!(d1.as_secs() == 2u64);
assert!(d1.subsec_millis() == 500u32);
assert!(d1.subsec_micros() == 500_000u32);
assert!(d1.subsec_nanos() == 500_000_000u32);
assert!(d1.as_millis() == 2500u128);
assert!(d1.as_micros() == 2_500_000u128);
assert!(d1.as_nanos() == 2_500_000_000u128);
assert!(d1.as_secs_f64() == 2.5f64);
assert!(d1.as_secs_f32() == 2.5f32);

let d_micros = Duration::from_micros(1234u64);
let d_nanos = Duration::from_nanos(1_234_000u64);
assert!(d_micros == d_nanos);

let d_f64 = Duration::from_secs_f64(1.25f64);
let d_f32 = Duration::from_secs_f32(1.25f32);
assert!(d_f64 == Duration::from_millis(1250u64));
assert!(d_f32 == Duration::from_millis(1250u64));

// Copy semantics & operator `+`, checked & saturating ops.
let a = Duration::from_secs(3u64);
let b = Duration::from_secs(2u64);
let sum = a + b;
assert!(sum == Duration::from_secs(5u64));
assert!(a.checked_add(b) == Some(Duration::from_secs(5u64)));
assert!(a.checked_sub(b) == Some(Duration::from_secs(1u64)));
assert!(b.checked_sub(a) == None);
assert!(b.saturating_sub(a) == Duration::zero());
assert!(a.checked_mul(4u32) == Some(Duration::from_secs(12u64)));
assert!(a.checked_div(2u32) == Some(Duration::from_millis(1500u64)));
assert!(a.checked_div(0u32) == None);
assert!(a.saturating_add(b) == Duration::from_secs(5u64));
assert!(a.saturating_mul(3u32) == Duration::from_secs(9u64));

assert!(b < a);
assert!(a > b);
assert!(!format!("{:?}", a).is_empty());

let mut dmap: HashMap<Duration, i32> = HashMap::new();
dmap.insert(a, 30);
dmap.insert(b, 20);
assert!(dmap.get_cloned(&Duration::from_secs(3u64)) == Some(30));

// Instant: monotonic clock, sleep, Copy, comparisons, checked arithmetic.
let t0 = Instant::now();
time::sleep(Duration::from_millis(5u64));
let t1 = Instant::now();
assert!(t1 >= t0);
assert!(t1.duration_since(t0) >= Duration::from_millis(1u64));
assert!(t0.elapsed() >= Duration::from_millis(1u64));
assert!(t1.checked_duration_since(t0).is_some());
assert!(t0.saturating_duration_since(t1).is_zero());
if t1 > t0 {
    assert!(t0.checked_duration_since(t1) == None);
}
let t_plus = t0.checked_add(Duration::from_secs(10u64)).unwrap();
assert!(t_plus > t0);
assert!(t_plus.checked_sub(Duration::from_secs(10u64)) == Some(t0));
assert!(!format!("{:?}", t0).is_empty());

let mut imap: HashMap<Instant, i32> = HashMap::new();
imap.insert(t0, 1);
assert!(imap.get_cloned(&t0) == Some(1));

// SystemTime + SystemTimeError.
let epoch = SystemTime::unix_epoch();
let now = SystemTime::now();
assert!(now > epoch);
let since_epoch = now.duration_since(epoch).unwrap();
assert!(since_epoch.as_secs() > 1_700_000_000u64);
assert!(epoch.elapsed().is_ok());
let future = now.checked_add(Duration::from_secs(60u64)).unwrap();
assert!(future.checked_sub(Duration::from_secs(60u64)) == Some(now));
let err: SystemTimeError = now.duration_since(future).unwrap_err();
assert!(err.duration() == Duration::from_secs(60u64));
assert!(format!("{}", err) == "second time provided was later than self");
assert!(format!("{:?}", err).contains("SystemTimeError"));
assert!(!format!("{:?}", now).is_empty());

let mut smap: HashMap<SystemTime, i32> = HashMap::new();
smap.insert(epoch, 1970);
assert!(smap.get_cloned(&SystemTime::unix_epoch()) == Some(1970));

true
"#;

    let mut engine = rils_runtime::Engine::new();
    let interpreted = engine.eval_value(source).unwrap_or_else(|error| {
        panic!(
            "interpreter rejected std::time:\n{}",
            error.render("std_time.rils", source)
        )
    });

    let compiled = compile(source).unwrap_or_else(|error| {
        panic!(
            "compiler rejected std::time:\n{}",
            error.render("std_time.rils", source)
        )
    });
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    let mut host = BytecodeHost::standard();
    host.enable_standard_time().unwrap();

    let vm_value = compiled
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("vm rejected std::time: {error}"));
    let loaded_value = loaded
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("reloaded vm rejected std::time: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("reloaded vm", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }

    // Invalid floating-point duration inputs fail cleanly with runtime errors (no Rust panic).
    for invalid in [
        "core::time::Duration::from_secs_f64(-1.0f64)",
        "core::time::Duration::from_secs_f32(-0.5f32)",
        "core::time::Duration::new(18446744073709551615u64, 2_000_000_000u32)",
    ] {
        assert!(engine.eval_value(invalid).is_err(), "interp: {invalid}");
        assert!(
            compile(invalid)
                .unwrap()
                .execute_value_with_host(&host)
                .is_err(),
            "vm: {invalid}"
        );
    }
}

#[test]
fn std_time_capability_gating_allows_duration_but_blocks_clocks_and_sleep() {
    // 1. Duration works even with zero std capabilities allowed.
    let duration_only = r#"
use std::time::Duration;
let d = Duration::from_millis(250u64) + Duration::from_millis(750u64);
d.as_secs() == 1u64
"#;
    let deny_all = StdPermissions::allow::<[&str; 0], &str>([]).unwrap();
    let mut engine = rils_runtime::Engine::new();
    engine.set_std_permissions(deny_all.clone());
    assert_eq!(
        engine
            .eval_value(duration_only)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    let host_none = BytecodeHost::with_std_permissions(&deny_all).unwrap();
    assert_eq!(
        compile(duration_only)
            .unwrap()
            .execute_value_with_host(&host_none)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );

    // 2. Clocks and sleep are denied by default BytecodeHost::standard() and by `deny(["time"])`.
    let deny_time = StdPermissions::deny(["time"]).unwrap();
    engine.set_std_permissions(deny_time.clone());
    let host_deny_time = BytecodeHost::with_std_permissions(&deny_time).unwrap();

    for source in [
        "std::time::Instant::now()",
        "std::time::SystemTime::now()",
        "std::time::SystemTime::unix_epoch()",
        "std::time::sleep(std::time::Duration::from_millis(1u64))",
    ] {
        let compiled = compile(source).unwrap();
        let default_err = compiled
            .execute_value()
            .expect_err(&format!("default host must deny `{source}`"))
            .to_string();
        assert!(
            default_err.contains("capability `std::time`")
                && default_err.contains("not authorized"),
            "default host error for `{source}`: {default_err}"
        );

        let interp_err = engine
            .eval_value(source)
            .expect_err(&format!("interpreter denylist must reject `{source}`"))
            .to_string();
        assert!(
            interp_err.contains("capability `std::time`") && interp_err.contains("not authorized"),
            "interpreter error for `{source}`: {interp_err}"
        );

        let vm_err = compiled
            .execute_value_with_host(&host_deny_time)
            .expect_err(&format!("VM denylist must reject `{source}`"))
            .to_string();
        assert!(
            vm_err.contains("capability `std::time`") && vm_err.contains("not authorized"),
            "VM error for `{source}`: {vm_err}"
        );
    }
}
