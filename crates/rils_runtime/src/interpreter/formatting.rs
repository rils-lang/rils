use super::*;
use rils_frontend::format::FormatSpec;

impl Interpreter {
    pub(crate) fn format_debug(&mut self, value: &Value) -> Result<String, RuntimeError> {
        let env = self.env.clone();
        rils_execution::with_env_config(&env, || {
            self.steps = 0;
            self.pending_return = None;
            self.pending_loop_flow = None;
            self.format_value(
                value,
                &FormatSpec {
                    kind: rils_frontend::format::FormatKind::Debug,
                    ..Default::default()
                },
                Span::default(),
            )
        })
    }

    pub(super) fn format_value(
        &mut self,
        value: &Value,
        spec: &FormatSpec,
        span: Span,
    ) -> Result<String, RuntimeError> {
        if let Some(formatter) = &self.host_value_formatter
            && let Some(rendered) = crate::formatting::format_host(value, spec, formatter.as_ref())
                .map_err(|message| RuntimeError::new(message, span))?
        {
            return Ok(rendered);
        }
        let rendered = crate::formatting::format_script(
            value,
            spec,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                RuntimeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })?;
        match rendered {
            Some(rendered) => Ok(rendered),
            None => crate::formatting::format_value(value, spec)
                .map_err(|message| RuntimeError::new(message, span)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate_binding(source: &str, name: &str) -> (Interpreter, Value) {
        let tokens = crate::lexer::lex(source).expect("source should lex");
        let program =
            crate::parser::parse_with_native_macros(tokens, crate::macros::STANDARD_NATIVE_MACROS)
                .expect("source should parse");
        let analysis = rils_frontend::analysis::analyze_program(&program);
        let mut interpreter = Interpreter::new();
        interpreter
            .execute_with_analysis(&program, &analysis)
            .expect("source should execute");
        let value = interpreter
            .globals
            .borrow()
            .get(name)
            .expect("binding should exist");
        (interpreter, value)
    }

    #[test]
    fn custom_display_writes_through_formatter() {
        let (mut interpreter, value) = evaluate_binding(
            r#"
                struct Label { value: i32 }
                impl Display for Label {
                    fn fmt(&self, formatter: &mut Formatter) -> Result<(), FormatError> {
                        formatter.write_str("custom label")
                    }
                }
                let label = Label { value: 1 };
            "#,
            "label",
        );
        assert_eq!(
            interpreter
                .format_value(&value, &FormatSpec::default(), Span::default())
                .unwrap(),
            "custom label"
        );
    }

    #[test]
    fn derived_debug_uses_nested_custom_debug() {
        let (mut interpreter, value) = evaluate_binding(
            r#"
                struct Leaf { value: i32 }
                impl Debug for Leaf {
                    fn fmt(&self, formatter: &mut Formatter) -> Result<(), FormatError> {
                        formatter.write_str("special leaf")
                    }
                }
                #[derive(Debug)]
                struct Wrapper { leaf: Leaf }
                let wrapper = Wrapper { leaf: Leaf { value: 1 } };
            "#,
            "wrapper",
        );
        assert_eq!(
            interpreter
                .format_value(
                    &value,
                    &FormatSpec {
                        kind: rils_frontend::format::FormatKind::Debug,
                        ..Default::default()
                    },
                    Span::default()
                )
                .unwrap(),
            "Wrapper { leaf: special leaf }"
        );
    }
}
