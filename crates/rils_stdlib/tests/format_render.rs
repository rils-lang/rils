use rils_stdlib::{
    native,
    stdlib::fmt::{finish_rendered, format_arguments_with},
};
use rils_syntax::{FloatType, IntegerType, Type};
use rils_value::{DynamicLayout, DynamicValue};

fn native_value<T: 'static>(ty: Type, value: T) -> DynamicValue {
    DynamicValue::from_rust(DynamicLayout::of::<T>(ty), value).unwrap()
}

fn format_native(format: &str, arguments: &[DynamicValue]) -> Result<String, String> {
    format_arguments_with(format, arguments, |value, spec| {
        let view = value.view();
        let rendered = native::registry()
            .render_leaf(&view.leaf()?, spec)
            .expect("standard-library value must register its formatting policy")?;
        Ok(finish_rendered(rendered, spec))
    })
}

#[test]
fn formats_common_rust_style_specs() {
    assert_eq!(
        format_native(
            "value={:+6} hex={:#x} float={:.2}",
            &[
                native_value(Type::I32, 12_i32),
                native_value(Type::Integer(IntegerType::U8), 15_u8),
                native_value(Type::F64, 1.234_f64),
            ],
        )
        .unwrap(),
        "value=   +12 hex=0xf float=1.23"
    );
    assert_eq!(
        format_native(
            "{:+06} {:#06x}",
            &[
                native_value(Type::I32, 12_i32),
                native_value(Type::Integer(IntegerType::U8), 15_u8),
            ],
        )
        .unwrap(),
        "+00012 0x000f"
    );
    assert_eq!(
        format_native("{:?}", &[native_value(Type::String, String::from("hello"))],).unwrap(),
        "\"hello\""
    );
    assert_eq!(
        format_native(
            "{:.2}",
            &[native_value(Type::Float(FloatType::F32), 1.234_f32)]
        )
        .unwrap(),
        "1.23"
    );
}

#[test]
fn numeric_width_preserves_signs_and_base_prefixes() {
    for (format, value, expected) in [
        ("{:06}", 12, "000012"),
        ("{:06}", -12, "-00012"),
        ("{:+06}", 12, "+00012"),
        ("{:+06}", -12, "-00012"),
        ("{:+06}", 0, "+00000"),
        ("{:>6}", -12, "   -12"),
        ("{:<6}", -12, "-12   "),
        ("{:^6}", 12, "  12  "),
        ("{:06}", 1234567, "1234567"),
    ] {
        assert_eq!(
            format_native(format, &[native_value(Type::I32, value)]).unwrap(),
            expected,
            "{format}, {value}"
        );
    }
    for (format, expected) in [
        ("{:#06x}", "0x000f"),
        ("{:#06X}", "0x000F"),
        ("{:#08b}", "0b001111"),
        ("{:#06o}", "0o0017"),
        ("{:+#08x}", "+0x0000f"),
        ("{:+#08X}", "+0x0000F"),
        ("{:+#08b}", "+0b01111"),
        ("{:+#08o}", "+0o00017"),
        ("{:#6x}", "   0xf"),
        ("{:<#6x}", "0xf   "),
        ("{:*^#7x}", "**0xf**"),
        ("{:#02x}", "0xf"),
    ] {
        assert_eq!(
            format_native(
                format,
                &[native_value(Type::Integer(IntegerType::U8), 15_u8)]
            )
            .unwrap(),
            expected,
            "{format}"
        );
    }
}

#[test]
fn radix_flag_combinations_match_rust_for_unsigned_and_negative_values() {
    fn check<T>(ty: Type, value: T)
    where
        T: std::fmt::Binary + std::fmt::Octal + std::fmt::LowerHex + std::fmt::UpperHex + 'static,
    {
        macro_rules! compare_formats {
            ($($format:literal),+ $(,)?) => {{
                let cases = [$(($format, format!($format, value))),+];
                let arguments = [native_value(ty, value)];
                for (format, expected) in cases {
                    assert_eq!(format_native(format, &arguments).unwrap(), expected, "{format}");
                }
            }};
        }
        compare_formats!(
            "{:b}", "{:+b}", "{:#b}", "{:+#b}", "{:08b}", "{:+08b}", "{:#08b}", "{:+#08b}", "{:o}",
            "{:+o}", "{:#o}", "{:+#o}", "{:08o}", "{:+08o}", "{:#08o}", "{:+#08o}", "{:x}",
            "{:+x}", "{:#x}", "{:+#x}", "{:08x}", "{:+08x}", "{:#08x}", "{:+#08x}", "{:X}",
            "{:+X}", "{:#X}", "{:+#X}", "{:08X}", "{:+08X}", "{:#08X}", "{:+#08X}",
        );
    }

    check(Type::Integer(IntegerType::U8), 15_u8);
    check(Type::Integer(IntegerType::U8), 0_u8);
    check(Type::Integer(IntegerType::I8), -15_i8);
}

#[test]
fn layout_uses_unicode_characters_and_preserves_sign_and_radix_prefix() {
    for (format, content, expected) in [
        ("{}", "界🙂", "界🙂"),
        ("{:5}", "界🙂", "   界🙂"),
        ("{:<5}", "界🙂", "界🙂   "),
        ("{:^5}", "界🙂", " 界🙂  "),
        ("{:界>4}", "🙂", "界界界🙂"),
        ("{:🙂^4}", "界", "🙂界🙂🙂"),
        ("{:1}", "界🙂", "界🙂"),
        ("{:03}", "界", "00界"),
        ("{:08}", "0Xf", "0X00000f"),
        ("{:08}", "-0xf", "-0x0000f"),
        ("{:08}", "-0Xf", "-0X0000f"),
        ("{:08}", "+0xf", "+0x0000f"),
        ("{:08}", "-0b1", "-0b00001"),
        ("{:08}", "-0o7", "-0o00007"),
        ("{:<06}", "12", "000012"),
    ] {
        let result = format_arguments_with::<_, String>(format, &[content], |value, spec| {
            Ok(finish_rendered((*value).to_owned(), spec))
        })
        .unwrap();
        assert_eq!(result, expected, "{format}, {content}");
    }
}

#[test]
fn generic_arguments_are_borrowed_and_rendered_in_placeholder_order() {
    // No Clone or formatting trait is required by argument assembly.
    struct Argument(&'static str);
    let arguments = [Argument("first"), Argument("second")];
    let mut visits = Vec::new();
    let result =
        format_arguments_with::<_, String>("{{{1}}} {0} {1}", &arguments, |value, spec| {
            visits.push(value.0);
            Ok(finish_rendered(value.0.to_owned(), spec))
        })
        .unwrap();
    assert_eq!(result, "{second} first second");
    assert_eq!(visits, ["second", "first", "second"]);
}

#[test]
fn missing_arguments_and_renderer_errors_stop_at_the_failing_placeholder() {
    for (format, arguments, missing, rendered) in [
        ("{}", &[][..], 0, 0),
        ("{} {}", &["first"][..], 1, 1),
        ("{2}", &["first", "second"][..], 2, 0),
        ("{0} {2} {1}", &["first", "second"][..], 2, 1),
    ] {
        let mut visits = 0;
        let error = format_arguments_with::<_, String>(format, arguments, |value, _| {
            visits += 1;
            Ok((*value).to_owned())
        })
        .unwrap_err();
        assert_eq!(
            error,
            format!("format placeholder references missing argument {missing}")
        );
        assert_eq!(visits, rendered, "{format}");
    }

    let mut visits = Vec::new();
    let error = format_arguments_with::<_, String>("{} {} {}", &[1, 2, 3], |value, _| {
        visits.push(*value);
        if *value == 2 {
            Err("render failure".to_owned())
        } else {
            Ok(value.to_string())
        }
    })
    .unwrap_err();
    assert_eq!(error, "render failure");
    assert_eq!(visits, [1, 2]);
}

#[test]
fn syntax_errors_are_reported_before_rendering() {
    for format in ["{", "}", "{} {0}", "{:invalid}"] {
        let mut visits = 0;
        let result = format_arguments_with::<_, String>(format, &["value"], |value, _| {
            visits += 1;
            Ok((*value).to_owned())
        });
        assert!(result.is_err(), "{format}");
        assert_eq!(visits, 0, "{format}");
    }
}
