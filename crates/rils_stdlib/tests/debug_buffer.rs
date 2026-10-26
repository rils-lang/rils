use rils_stdlib::stdlib::fmt::FormatterBuffer;

#[test]
fn nested_debug_callbacks_share_depth_and_restore_the_callers_context() {
    for (alternate, expected) in [
        (false, "Outer { pair: Choice::One(42), empty: Empty {} }"),
        (
            true,
            "Outer {\n    pair: Choice::One(\n        42,\n    ),\n    empty: Empty {},\n}",
        ),
    ] {
        let buffer = FormatterBuffer::new(alternate);
        buffer
            .write_debug_record("Outer", [("pair", &true), ("empty", &false)], |pair| {
                assert_eq!(buffer.depth(), 1);
                if *pair {
                    buffer.write_debug_tuple("Choice::One", [&42], |value| {
                        assert_eq!(buffer.depth(), 2);
                        buffer.write_str(&value.to_string());
                        Ok::<_, ()>(())
                    })?;
                } else {
                    buffer.write_debug_record::<(), ()>("Empty", [], |_| unreachable!())?;
                }
                assert_eq!(buffer.depth(), 1);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(buffer.depth(), 0);
        assert_eq!(buffer.finish(), expected);
    }
}

#[test]
fn failed_child_rendering_restores_every_enclosing_depth() {
    for alternate in [false, true] {
        let buffer = FormatterBuffer::new(alternate);
        buffer.set_depth(2);
        let mut visited = Vec::new();
        let result = buffer.write_debug_record("Outer", [("first", &1), ("last", &2)], |value| {
            visited.push(*value);
            buffer.write_debug_tuple("Nested", [value], |_| {
                assert_eq!(buffer.depth(), 4);
                Err("child formatting failed")
            })
        });
        assert_eq!(result, Err("child formatting failed"));
        assert_eq!(visited, [1]);
        assert_eq!(buffer.depth(), 2);
        buffer
            .write_debug_tuple::<(), ()>("Empty", [], |_| unreachable!())
            .unwrap();
        assert_eq!(buffer.depth(), 2);
        assert!(buffer.finish().ends_with("Empty()"));
    }
}
