# rils_syntax

Rils 的共享语法层，包含 lexer、parser、AST、源码位置和语法类型模型。

该 crate 不依赖 runtime、builtins 或静态分析，可同时用于普通源码和构建期标准库声明解析。
`Option<T>`、`Result<T, E>` 与其他命名类型一样在 AST 中保留为 `Type::Named`，
不在解析阶段认定其属于标准库。语义使用方应通过 frontend 的 `DeclarationTypeResolver`
解析声明身份后取得 `Type::Option` / `Type::Result`，类型参数数量也由共享语义阶段校验。
`rils_quote!` 生成待解析的 Rils 声明，派生展开时会使用原声明的位置解析为 AST；
`rils_quote_tokens!` 生成可组合片段。
派生通过 `NativeDeriveDefinition` 注册；回调接收声明及所在词法作用域的未展开语句。
注册项的 `field_traits` 声明每个字段需要满足的 trait；该约束由前端在类型解析后检查，
语法层只负责展开。自定义注册项没有字段要求时填写 `&[]`。
裸解析入口不附带任何标准库派生，包括 `Debug`。需要完整语言解析时使用
`rils_frontend::parse`，或调用 `parse_with_native_macros_and_derives` 并显式传入注册表。
过程宏实现在独立的 `rils_syntax_macros` crate 中，由本 crate 统一导出。
