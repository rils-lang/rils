use rils_syntax::ast::GenericParameter;

/// Derive bounds belong to the standard-library generator, including bounds
/// already required by the original type declaration.
pub(crate) fn generics(parameters: &[GenericParameter], required: &str) -> (String, String) {
    if parameters.is_empty() {
        return (String::new(), String::new());
    }
    let declarations = parameters
        .iter()
        .map(|parameter| {
            let mut bounds = parameter
                .bounds
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            if !bounds.iter().any(|bound| bound == required) {
                bounds.push(required.into());
            }
            format!("{}: {}", parameter.name, bounds.join(" + "))
        })
        .collect::<Vec<_>>();
    let names = parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect::<Vec<_>>();
    (
        format!("<{}>", declarations.join(", ")),
        format!("<{}>", names.join(", ")),
    )
}
