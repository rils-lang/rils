# Changelog

本文档记录 Rils 的用户可见变化和升级注意事项。尚未正式发布的内容始终放在最上方的
`Unreleased`；正式版本按 SemVer 从新到旧排列。

## Unreleased

- 字符串分割等标准库生成器可复用已解析的输出布局，`for` 和显式 `next()` 消费元素时的临时分配减少。已有 v8 字节码可直接受益。

- 解释器和字节码 VM 会复用相同引用类型的句柄布局，减少集合查询、字符串迭代和脚本函数传引用时的临时分配。已有 v8 字节码可直接使用。

- 连续向 `Vec`、`VecDeque` 追加标量或用户结构体时，集合只为新写入的元素传递类型声明。原生集合方法也会复用实参已有的布局。已有 v8 字节码可直接受益。

- `HashMap` 和 `HashSet` 使用哈希索引定位键。重复查询和更新会复用已存键的哈希，碰撞时调用键类型声明的相等比较。解释器及已有 v8 字节码均可使用。

- 字节码的十二种整数均可按自身宽度使用紧凑槽。函数内同时使用结构体、集合、借用或调用时，独立的整数循环也能获得加速。已有 v8 完整和裁剪镜像在加载时即可使用此优化。

- 重新编译源码后，循环中的赋值和语句块会跳过无人使用的 `()` 结果，减少 VM 执行的指令数。

- 字节码在编译或加载时绑定标准库原生方法，减少循环调用字符串、数值和集合方法时的查找开销。现有 v8 完整镜像和裁剪镜像可以直接加载。

- **CLI 输出行为变更。** 运行文件或项目时，标准输出默认只包含程序写出的内容。字节码也能直接使用 `print!` 和 `println!`。原先从字节码命令的标准输出读取返回值的脚本，请改用 `rils run --print-result app.rilbc`。该选项也适用于源码和项目目录，成功结束时会回显非 `()` 返回值。

- `rils compile --strip` 可生成体积更小的字节码，默认构建仍保留源码诊断位置。Rust API 增加 `to_stripped_bytes` 与 `write_stripped_file`。记录与枚举构造、struct 解构和所有枚举变体模式均使用声明索引，格式号沿用实验性 v8。升级运行时后，请从源码重新生成含旧构造指令或旧具名、元组、单元变体模式的 `.rilbc`、Unity `.bytes` 和内嵌字节码的 `.rilslib`。

- 在模块级函数体内改字面量或重命名局部变量时，Analyzer 会复用其他模块的分析结果，加快诊断、补全和悬停。函数签名或声明位置变化仍会更新跨文件提示与跳转。

- VS Code 连续输入时按编辑范围同步文本。补全和悬停到达后会立即处理此前的改动，未写完的表达式可以复用项目声明，减少等待。

- VS Code 的推导类型提示支持逐个类型悬停和跳转，并随绑定的后续用法更新。手写类型注解、构造器路径和行内提示中的内建类型都可以跳到同一份标准库声明或说明。

- 模块内声明与命名结构体字段支持 `pub(self)`、`pub(super)`、`pub(in 路径)` 和 `pub(crate)`。受限的导入和重导出遵循声明的模块与包边界。
- 破坏性变更：宿主通过字节码完整名称调用函数时会检查所有父模块的可见性。原先通过私有模块路径调用的宿主入口，需要移到公开模块、公开该路径，或在公开模块提供入口函数。

- 破坏性变更：命名结构体的字段默认在定义模块及其子模块内可见。以前从其他模块直接读写、构造或解构的字段，需要按使用范围加上 `pub(crate)` 或 `pub`，也可以改用定义模块提供的方法。Analyzer 的字段补全按访问位置筛选，悬停显示声明的可见性。

- 字节码现在可以直接读取 `make().value`。解释器和 VM 都支持在临时结果上连续访问结构体字段、元组位置和数组索引，拥有型字段沿用 Copy 或移出语义。

- 泛型函数体使用源码固有方法时会检查所属 `impl` 的约束。缺少约束的点号调用、关联调用和方法值在声明处报错，编辑器补全按当前函数的约束筛选方法。

- Rust API 迁移：手写 `BuiltinSignature` 时需填写 `parameter_names`，按 `parameters` 的顺序列出参数名并排除接收者。通过标准库声明宏定义的签名会自动生成这份列表。
- Analyzer 的方法悬停显示泛型 impl、原始签名和调用处类型绑定，也能定位 `collect_vec` 等 trait 默认方法。方法补全显示接收者与具体参数类型。元组点号补全列出位置字段，悬停显示如 `pub 1: string` 的类型信息。
- 无法解析的名称、导入、成员、构造器和调用目标会在静态检查时报错，即使它们位于未调用的函数中。悬停显示对应诊断，补全和参数提示按光标处的声明解析。
- 仅在原生负载上注册的方法不能作为脚本调用或 `for` 循环的静态依据。已有宿主集成需要在脚本可见的接口中声明所调用的方法或迭代 trait，或通过已注册的模块函数操作该负载。
- 宿主关联函数按注册路径解析。例如要支持 `GameObject::create()`，应注册 `unity_engine::GameObject::create`。注册在 `unity_engine::game_object` 模块下的普通函数仍通过该模块调用。

- 修复单独打开项目源码或在编辑器运行期间打开新项目时，跨文件导入丢失符号种类和函数签名、局部变量误报无法推导类型的问题。

- 新增可运行的 Base64 项目示例，演示二进制附件在 data URL、下载路径及自定义字母表协议中的编码和解码。

- 修复泛型枚举通过类型别名构造时漏报的参数类型错误。Analyzer、解释器和字节码编译器会在执行前检查变体的实参和具名字段。

- VS Code 可在 trait 路径后补全方法和关联类型，在枚举路径后选择变体，在结构体字面量中按当前位置补全剩余字段。输入未完成时也能补全当前文件里的类型名。

- 修复 VS Code 中连续多条语句缺少分号、成员名或调用参数尚未写完时，周围代码丢失语义高亮和悬停的问题。成员补全、参数提示和行内类型现在可以在这些编辑状态下使用。

- VS Code 的 F12 按调用处选中的方法跳转，支持跨文件的手写 trait 实现。参数提示现在识别 trait 路径、导入别名和限定调用，区分点号调用与显式传入的接收者，并显示已推导的方法泛型实参。

- VS Code 悬停可展开 trait 的关联类型和方法。点号调用、trait 路径和显式限定调用显示所选 trait 实现、方法签名、实现约束及调用处的类型实参。修复通过 trait 名调用用户定义方法时可能无法推导返回类型的问题。

- 修复 VS Code 将泛型约束中的内建 trait 显示为 `type Iterator` 的问题，导入别名也可查看原 trait 的声明与文档。修复 `#[derive]` 生成的方法覆盖 `struct`、`enum` 关键字高亮和类型悬停的问题。

- 修复无后缀数值在 `match` 分支和函数返回值之间的类型推导。检查结束时仍含未知类型的局部绑定会在执行前报错。旧代码可补全元素或返回类型，宿主函数可注册带返回类型的签名。
- VS Code 的悬停提示用 Rils 语法显示所属模块和类型，内建类型直接显示名称和标准库文档，宏调用也可悬停查看。script 的高亮、悬停和大纲只显示当前文件的源码符号。

- 解释器现在能在 `match` 中识别通过 `Engine::register_host_contract_types` 注册的枚举。解释器和 VM 均按声明匹配稀疏判别值。匹配 flags 类型时须保留兜底分支，以覆盖未命名的位组合。

- 解释器和 VM 在尝试嵌套 `match` 分支时直接读取结构体和枚举字段，减少检查变体与字面量时的临时分配。

- 修复 `match` 在嵌套结构体解构和多字段枚举变体上误报分支不全的问题。缺少字段组合时，诊断会显示未覆盖的模式。

- 修复 `match` 中无后缀数值模式忽略匹配类型的问题，例如 `1` 可以命中 `1u8`，嵌套字段遵循同一规则。越界整数和类型不匹配的标量模式会在执行前报错。旧代码若用 `1i32` 匹配 `u8`，请改用 `1` 或 `1u8`。

- 修复 `match` 把可见标量常量当作分支变量的问题。`const OK: i32 = 1` 的模式 `OK` 只匹配 `1`。导入别名、跨模块路径和嵌套模式同样按值匹配。旧代码若要捕获任意值，请使用新的绑定名或 `_`。

- **破坏性文件入口调整。** 文件外层有可执行语句时是 script，只可作为入口。只有声明的 lib 可以导入。目录默认执行 `main.rils`，显式路径可以运行其他 script 或带零参数 `fn main()` 的 lib。旧脚本若末行调用自己的 `main()`，删除该行；旧模块的顶层操作可移入函数，由入口显式调用。script 的顶层局部变量需作为参数传入具名函数。没有入口的库资产仍可按名调用，重新编译的库资产需使用识别库标记的 v8 运行时。

- **破坏性模块变更。** lib、script 和内联模块支持显式类型的 `const`、`static` 和 `static mut`，可通过 `pub` 导出。初始化支持字面量、元组、固定数组和常量引用，编译器检查前向依赖和循环。宿主实例在首次调用前具有静态初值，重复调用保留修改。旧内联模块的顶层 `let` 请迁移为常量或静态量，输出及计算移入由入口调用的函数。使用新声明的字节码资产需要支持模块数据表的 v8 运行时。

- 模块函数支持前向调用，也可通过具名导入、别名和通配重导出相互引用。解释器与字节码按同一份声明解析导入。模块内可以在 `use` 之前调用或引用导入的标准库和宿主函数，Analyzer 也能识别其签名。

- 修复解释器中的前向类型导入。子模块可以导入父模块稍后声明的类型，跨文件别名也按原声明绑定。用户定义的 `Option` 等同名类型可与显式导入的标准库类型同时使用。

- 枚举模式统一按声明身份解析：`Some/None/Ok/Err` 支持用户同名变体、导入别名、透明类型别名和跨模块重导出；类型推断、穷尽检查、Analyzer 导航与两种执行后端保持一致。借用模式绑定保留来源作用域，阻止返回局部负载引用。未冻结的 v8 移除旧 sum 专用模式标签；含旧模式的 `.rilbc`、`.bytes`、`.rilslib` 需重新编译，格式版本号不变。

- 标准库类型与 trait 可直接通过 `pub use` 重导出，支持别名链、跨文件和通配汇合；复用标准库声明身份与类型参数，修复原生类型被拒绝导出、Option/Result 别名被误当成用户类型，以及重复导入同一类型被误报冲突的问题。不同声明的同名导出仍报错，Analyzer 同步补全与类型信息。

- 整数、浮点运算直接使用标准库声明生成的原生结果构造器，已知原生负载省去通用输入投影和输出计划转换；组合存储保留受检转换，溢出、除零及浮点特殊值语义不变。

- CLI 的源码、项目目录、字节码及 REPL 默认步数预算从 100 万放宽为平台的 `usize::MAX`，新增 `--max-steps N` 正整数选项。需要保留旧上限时传入 `--max-steps 1000000`；嵌入 API 的默认预算及调用深度限制不变。

- 消除整数、浮点算术结果及原生字段转换中用于类型判定的重复布局分配，保留标准库声明生成的转换与校验；新增 `vm-modular-loop` release 基准，分别观察循环耗时与分配量。语言语义、宿主 ABI 与字节码格式不变。

- 用户根作用域的 struct、enum、类型别名、trait、函数及显式导入可遮蔽 prelude 名称；显式标准库路径保留原生类型身份。解释器、VM、字节码加载及 Analyzer 共用解析规则，真正的重复声明仍报错。用户同名枚举变体按导入声明匹配，见 [模块与 Prelude](docs/language/08-modules-and-standard-library.md)。

- Analyzer 工作区加载和编辑直接复用项目最终文件结果，移除更新前后重复的文档分析；跨文件调用、回调契约和 trait 诊断统一来自共享前端。修复成员名与结构体构造路径的部分源码范围丢失文件身份的问题，字段跳转、补全及泛型名称遮蔽保持原有语义。当前语法错误和临时补全恢复仍与缓存结果分开。

- Analyzer 编辑和查询复用共享前端的项目声明与导出快照；更新按依赖顺序分析，模块补全不再重新扫描工作区导出。缓存校验源码输入、解析权限、宿主契约及依赖版本，语法错误恢复继续使用独立覆盖；新增真实 LSP release 性能复测入口，见 [Analyzer 文档](docs/analyzer.md#查询性能复测)。

- Analyzer 与共享前端为模块及模块层级声明保留跨编辑身份：插入、重排及函数体修改不会使已有声明重新编号，删除后重建使用新 ID；重导出改指向与签名变化仍刷新查询。临时语法错误保留最近有效声明，分析结果另行记录源码修订。使用 `CompilationSession::replace_project` 的 Rust 调用方须按其返回的 ModuleId 映射安装语法单元。身份范围和边界见 [Analyzer 文档](docs/analyzer.md#工作区分析)。

- 统一私有中间别名和枚举变体的重导出：公开声明可先在模块内部起私有别名，再显式 `pub use`；私有原声明不能借此公开。单元、元组及记录变体经别名后保留 enum 身份，解释器、字节码与 Analyzer 共用解析结果，支持构造、模式匹配和原声明导航。受限可见性语法尚未开放。

- 修复 Analyzer 打开、编辑文件后跨文件跳转退回导入位置，以及重导出或函数签名变化未同步到引用、诊断和补全的问题。真实 LSP 通知统一刷新所属项目语义；无关项目保留分析缓存。临时语法错误只保留声明用于恢复，旧源码范围不再用于新文本；关闭项目文件后恢复磁盘声明，独立文件重新打开复用源码身份。

- Analyzer 按项目隔离宿主契约：同名宿主函数、类型和 ID 不再跨项目冲突，分析、导出、补全、Hover、签名帮助及错误恢复使用同一项目上下文。Manifest 热重载逐项目提交，失败项目保留旧契约，其余项目继续更新；VS Code 保留配置的项目归属并监听显式外部 Manifest。**LSP 迁移：** 顶层 `hostManifestPaths` 仅作用于独立文件；项目覆盖改用 `hostManifestProjects: [{projectUri, hostManifestPaths}]`，默认项目发现无需显式传路径。详见 [Analyzer 文档](docs/analyzer.md#项目宿主契约)。

- struct、enum 和类型别名支持省略有默认值的尾部类型实参，与 trait 共用声明处解析及前序参数替换；未写类型实参的普通构造表达式仍由字段和上下文推断。共享前端检查参数数量、循环默认展开和具体 trait 约束，解释器、VM 与 Analyzer 使用相同结果；声明 hover 展示默认值，字段补全展示实例化后的类型。**迁移：** 函数、impl、方法与关联类型泛型列表中的默认值不再被忽略，须删除默认值并由调用处推断或显式传入；默认值只能引用之前声明的类型参数。

- 标准库与宿主函数支持 `pub use` 重导出，包括跨文件别名链、模块别名和通配导出。编译器与 Analyzer 共用外部声明身份，保留原始签名、宿主重载集合及 capability；无源码的外部函数不再需要虚构源码位置。私有、循环和歧义导出继续报错，同一函数通过多条通配路径导入时不会误报重复声明。字节码 v8 与包版本不变。
  **Rust 前端集成迁移：** `ExternalModuleExport.span` 改为 `Option<Span>`，有源码时使用 `Some(span)`，无源码时使用 `None`；`ExternalModuleExport` 与 `SymbolOccurrence` 新增 `external_function` 字段，普通源码声明填 `None`，外部函数填对应的 `ExternalFunction` 身份。

- 字节码支持把带 capability 的标准库与宿主函数保存、传参和返回，包括导入别名、跨文件函数返回及容器中的函数值。调用继续经过原导入的签名与授权检查；可变参数函数需要明确的固定函数类型上下文，Host Contract 重载按完整签名选择，歧义在函数路径处报错。复用现有函数表和导入指令，v8 编码不变。

- 原生回调从 Rust 声明保留 `Fn` / `FnMut` / `FnOnce` 能力要求，`core::ops` 导出函数及 Option/Result 方法与共享前端、Analyzer、解释器和 VM 使用同一契约；函数别名在原生入口验证，回调未执行的分支也不跳过检查。**迁移：** `apply_twice` 等重复回调入口不再接受只保证 `FnOnce` 的值；未知 `fn(...) -> ...` 参数应改为有 `FnMut` / `Fn` 约束的泛型参数。Rust `BuiltinSignature` 增加 `parameter_capabilities`（无约束填 `&[]`）；底层 `NativeCallback` 的实参必须是携带能力元数据的 `CallTarget`，不能再用普通数值或 unit 作为回调占位。字节码 v8 编码和包版本不变。

- 泛型自由函数和方法参数的 `Fn` / `FnMut` / `FnOnce` 约束接入共享前端与字节码实例化；解释器、编译器和 Analyzer 提前检查签名、捕获行为及可能重复消费。函数值携带调用能力，字节码加载校验能力标签与参数表，VM 调用边界继续验证。Iterator 的重复回调改为声明 `FnMut`。**迁移：** 需要重复调用的泛型回调应使用 `FnMut` 或 `Fn` 约束；仅有 `fn(...) -> ...` 签名的未知回调不能证明满足这两个约束，直接调用仍有运行时消费检查。未冻结的 v8 functions 编码增加能力字段，旧 `.rilbc` 需从源码重新编译；格式号与包版本不变。

- 本地 trait 可以为内建类型、tuple、数组、切片及引用实现，解释器、VM 和加载后的字节码按完整 Self 与 trait 身份调用；Analyzer 同步提供补全与签名。孤儿检查支持本地 trait 参数、引用及标准库显式标记的 `Box<T>` 本地性透传，并拒绝前置未覆盖参数及重叠实现。**迁移：** 内建、宿主等外部类型上的固有 impl 需改为本地 trait impl；字节码 v8 与包版本保持不变。

- 修复所有权检查按类型名和方法名覆盖 receiver 的问题：同名条件 trait 方法按具体类型、完整 trait 实例及泛型约束确定 `self`、`&self` 或 `&mut self`，不再受 impl 声明顺序影响。固有方法优先、绑定方法值、父 trait 方法和类型别名使用同一声明查询；不同 trait 即使 receiver 相同也仍报告歧义。

- 修复 trait 实现匹配将嵌套泛型误当作具体类型的问题：`Wrapper<i32>` 的实现不能证明任意 `Wrapper<T>` 满足约束，重复类型参数和数组长度必须一致，关联类型及同名方法候选共用严格匹配。传参时的数组转切片、引用转换和类型推断不再参与 trait 实现身份判断；原有合法调用推断保持不变。

- 固定数组和借用切片的方法、元素约束及数组 IntoIterator 使用各自的标准库声明；不再借用 Vec 的成员身份。数组长度从实际类型绑定，`[T]` 仍只能通过词法引用使用，数组与切片不支持改变长度的 Vec 方法。此前引用 Vec 成员符号的数组/切片字节码需从源码重新编译；未冻结的 v8 编码版本保持不变。

- 修复局部函数遮蔽模块或导入的同名函数时，泛型检查、类型推导及编译调用选错声明的问题；显式类型参数顺序、参数类型和 trait 约束均按实际绑定检查，函数值和跨文件别名保留同一函数身份。

- 共享前端统一检查模块私有函数和导入绑定的可见性，编译器不再允许通过直接调用、函数值或别名访问外部私有函数；解释器在执行语句前拒绝这些访问。定义模块及其子模块、合法公开重导出和 trait 默认方法保留原有定义环境。此前被字节码路径误接受的源码需改用公开入口，或按实际 API 设计显式增加 `pub`。

- 修复内联模块中的用户 trait 默认方法报 `default method module ... is unavailable`：默认方法绑定到定义模块的词法环境，覆盖模块初始化期间的嵌套、跨模块 impl 和重导出；方法体中的私有辅助函数和导入别名按定义处解析，显式覆盖保持优先。

- 修复解释器 `for` 循环误选同名固有方法或其他 trait 的 `next`：循环按标准 `Iterator` 身份绑定推进方法并复用该绑定；标准库默认迭代方法同步使用限定调用，跨模块关联类型保留声明身份。显式 `.next()` 仍遵循固有方法优先与 trait 歧义规则，借用来源和推进错误继续保留。

- 标准库 `#[rils_impl]` 支持导出有约束类型参数目标的通用实现，`Iterator -> IntoIterator` 的约束、关联类型和方法体由同一声明提供；泛型调用、解释器与 VM 共用该实现，用户 blanket impl 仍未开放。**Rust API 迁移：** `BLANKET_TRAIT_IMPLS` 名称关系表改为完整 `BUILTIN_IMPLS` 声明；删除 `BuiltinMethod::IteratorIdentity`，消费端通过共享声明查询选择并执行方法体。字节码 v8 编码与 C ABI 不变。
- 解释器在执行前拒绝共享前端报告的 impl 冲突、孤儿规则和封闭 trait 违规，与编译入口一致；同时实现 Iterator 与显式 IntoIterator 的类型须删除冲突的后者实现。

- 解释器普通源码入口和无 manifest 文件入口现在也在执行前检查共享前端的完整所有权诊断，与编译入口一致拒绝借用 receiver 的绑定函数值、借用结果存活期间的来源 move 等错误；诊断保留原始源码位置，出错前不执行脚本语句。合法的词法借用、拥有型回调及同一位置多个可变引用规则不变。

- 标准库声明宏新增 `cursor(T)` / `cursor((K, V))` 隐藏存储映射，Iter 及各集合 IntoIter 的推进统一执行 Rust Iterator 方法体；拥有型、借用型和原生生成器共用注册与输出转换，复用布局、投影和返回描述符。Rils 方法签名、适配器求值方式、C ABI 和 v8 编码不变。
  **Rust API 迁移：** 删除 `OwnedIteratorValue` 及 `Value::from_owned_iterator` / `from_borrowed_iterator`；使用 `NativeCursor::from_native` / `from_elements` 创建通用游标，再调用返回 `Result` 的 `Value::from_cursor(iterator_type, cursor)`。`NativeCallContext::publish_owned_iterator` 新增显式迭代器类型参数；由标准库声明方选择返回类型，执行层不再补默认 Iter 类型。
  Rust 声明宏不再将类型名 `Iterator<T>` 改写为 `Iter<T>`；需要通用游标时应直接声明 `Iter<T>`，trait 仍使用 `Iterator`。旧 Rust 别名 `rils_stdlib::stdlib::string::Iterator<T>` 也已移除，改用 `rils_stdlib::stdlib::iterator::Iter<T>`。

- 标准库 trait 默认方法统一按声明与 trait 身份分派，支持原生 receiver 的 trait 路径、导入别名和 UFCS 调用，例如 `Iterator::count(values.into_iter())`；默认方法缓存保留接收类型和 trait 实例，显式实现及原生入口优先。解释器、VM 和加载后的字节码使用同一方法体；迭代适配器的求值方式和 v8 编码不变。
  **Rust API 迁移：** `rils_frontend::append_bytecode_iterator_defaults` 更名为 `append_bytecode_trait_defaults`；移除 `rils_builtins::is_iterator_default_method`，查询声明中的默认方法体改用 `rils_frontend::builtin_trait_default(trait_name, method)`，按接收类型选择默认方法改用 `rils_frontend::standard_library::builtin_default_method_for_type`。
  默认方法链的 receiver 所有权检查覆盖解释与编译入口：借用 receiver 的绑定方法不能作为函数值传递；可改用 Copy 类型的按值 receiver，或普通函数。借用结果仍存活时不能消费其来源，需先结束该词法作用域。

- Rust 声明宏支持按具体语言类型绑定的泛型枚举方法转换，Option/Result 的已有查询、拥有型调用、可变 receiver、回调和工厂共用该协议；没有导出方法及受支持工厂的 `#[rils_enum]` 可通过 `#[rils_bound]` 显式启用转换能力。共享查询读取真实字段；可变调用在执行前校验，失败不再留下临时 `None`，方法报错或 unwind 后保留其有效修改，返回值转换在 receiver 恢复之后执行。没有新增可变 receiver 内的脚本回调；Rils 原生存储布局、C ABI 和 v8 编码不变。
- 修复泛型函数作为回调时的类型参数作用域混淆：例如 `map_error<T, E>` 向 `map_err` 传入 `pass<T>`，现在按实际回调参数 `E` 实例化，不再误用外层同名的 `T`；解释器、VM 和加载后的字节码保持一致。

- **破坏性变更：** 移除 `type_of` 及独立的 `clone/is_some/is_none/is_ok/is_err`（包括旧模块导出）；复制改用 `value.clone()` / `Clone::clone(&value)` 并实现 `Clone`，状态查询改用相应方法。标准库普通函数只在模块下提供，不自动进入全局或 prelude，仍可显式 `use` 导入。`Some/None/Ok/Err` 改为真实枚举变体导入，保留原有简写并支持限定路径与别名。旧字节码需从源码重编译，未冻结的 v8 版本号不变。
- 基础宏与函数入口统一使用标准库声明及上下文实现，格式化、断言和输出错误在解释器与 VM 中共享处理；宏参数数量由声明提前检查。**Rust API 迁移：** 标准宏列表改由 `rils_builtins::STANDARD_NATIVE_MACROS` 导出（frontend 继续转发）；解析完整语言源码使用 `rils_frontend::parse`，底层 syntax 解析按需显式传入宏。手工 `NativeMacroDefinition` 增加 `min_arity/max_arity/format`，`BuiltinDeclaration` 增加 `entry`；`NativeCallContext` 实现增加类型名、格式化与输出服务。标准库 Rust `io::print/println` 改为上下文入口。Engine/BytecodeHost 输出回调、C ABI 和 v8 编码不变。

- 通过 `BytecodeHost::register_function` 替换 `std::io::print/println` 时，回调改收原始实参，不再接收 VM 伪造的 `("{}", 已渲染字符串)`；捕获格式化文本请迁移到 `set_output_handler`。断言自定义消息改用统一的 `Display` 服务，支持脚本格式化实现；消息类型需提供 `Display`，也可改传字符串。

- 原生 Rust 调用的拥有型输入统一使用标准库 `NativeInput`，支持非 Clone 负载、嵌套 Option/Result/tuple/Vec 和通过 `#[rils_input]` 声明的公开字段 struct/enum（含经 Vec 递归的类型）。共享叶子保留原始借用，字符串按值参数不再隐式复制。**Rust API 迁移**：`NativeBridge::input` 改收拥有值，共享参数使用 `with_ref`；生成 helper、底层 `HostFunctionHandler` 和 `BytecodeHostHandler` 改收 `Vec<Value>`。Engine/BytecodeHost 借用式注册方法保持签名。原生普通函数及带按值参数的字符串方法使用 `call_native_owned_symbol`；执行层旧 `NativeValue` 和数值输入 trait 已删除。C ABI、语言所有权语义和 v8 编码不变。

- 标准库方法与 IO 共用可缓存的原生输出转换计划，支持嵌套迭代器及经 Vec/Iter 间接递归的 Rust 返回类型，保留惰性转换、完整类型与析构。Rust 自定义 `NativeOutput` 实现从 `into_native(self, layout)` 迁移为 `prepare(&impl OutputContext) -> Result<OutputPlan<Self>, String>`；组合类型通过 `register` 遍历依赖，再通过上下文获取子计划，惰性结果转换时用 `OutputRef::retain` 持有依赖。Rils 语法、C ABI 与 v8 编码不变。

- Rust 标准库声明宏支持普通自由函数的自动原生桥接，以及公开字段结构体、枚举的拥有型返回值转换。IO/文件系统接入同一生成链，保留结构化错误、路径、能力授权与输出回调；补齐编译后 `std::io::Error` 字段读取和 `ErrorKind` 模式匹配。

- 降低原生数组与集合的索引、嵌套字段读写开销：短期视图的常见路径以内联形式保存，深路径按需分配；缓冲区搬移复用连续活区间检查，避免逐项扫描整个重叠区间。保留部分 move、多个词法可变引用和跨容器投影检查。新增可配置数组/序列与嵌套深度的读写基准；路径分配与布局描述符分配分别评估。Rust 公共接口、Rils 语义、C ABI 与 v8 编码不变。

- 降低连续集合构造、插入/移除和消费迭代的临时分配，缩小新建空集合的固定开销；完整元素区仍检查部分 move 与嵌套容器。新增 `sequence-empty-headers` 基准，与已有短序列和批量元素场景共同测量内存及耗时。

- 数组和标准库 sequence 集合改为按元素布局连续存储；`Vec<i32>` 的元素步长为 4 字节，消费式迭代接管原缓冲区。部分 move 状态与租约放在拥有者侧，保留多个词法可变引用及递归集合支持。**Rust API 迁移：** `#[rils_storage(sequence(...), Wrapper)]` 必须增加 `backend = rils_stdlib::storage::Contiguous`（或自定义后端）；直接布局构造改用 `DynamicLayout::sequence::<B>` / `sequence_deferred::<B>`。数组描述查询使用 `array_item` / `field_count` / `field_layout`，`record_fields` 不再展开数组。标准连续序列的修改便捷方法从 `rils_stdlib::storage::SequenceMutation` 导入；`OwnedElements::from_values` 输入需为精确长度迭代器。`None` 预留完整进程内布局，不读写非活动负载。Rils 语法、C ABI 与 v8 编码不变。

- 标准库序列存储支持延迟元素布局：`Vec<Node>`、Map 条目、struct/enum 互递归及泛型参数逐层增长的递归结构可在解释器、VM 和字节码重载后使用。布局域按需缓存节点，独立子布局句柄保留域的寿命，域内依赖不形成强引用环。**Rust API 迁移：** 原生布局工厂改为接收 `&LayoutContext`，内联依赖使用 `resolve`，序列依赖使用 `defer` 与 `DynamicLayout::sequence_deferred`；自定义 `NativeLayoutProvider` 改为返回拥有型 `NativeLayoutSnapshot`。`sequence_item()` 改为返回 `Result<Rc<DynamicLayout>, String>`，仅判断种类时使用 `is_sequence()`；Option/变体子布局查询也返回拥有型句柄。v8 编码、C ABI 和版本号不变。
- 外部字节码的全部 struct/enum 声明现在执行与源码相同的内联递归检查，未使用的非法类型、重复声明及被篡改的标准库字段/泛型参数/opaque 属性会在加载、导出或执行前拒绝。宿主直接通过 `RecordLayoutResolver` 请求非法泛型布局也会提前报错，避免参数持续嵌套时无限展开；合法有限嵌套和原生间接布局保持可用。v8 编码与版本号不变。
- 修复泛型包装、enum 全部变体和跨文件别名中的无限内联递归漏检；参数持续变大的内联递归也在静态阶段拒绝，有限嵌套与未参与布局的泛型参数保持合法。标准库生成 `BuiltinDeclaration.layout`；手写原生元组句柄需声明 `#[rils_layout(independent)]` 或使用已有 storage/native 映射。该大小协议本身不提供子值遍历；序列延迟布局由存储声明另行生成。版本号与 v8 编码不变。

- Range 的有限整数实例、构造及方法注册由标准库声明统一生成，支持 `Range::from_bounds(start, end)` 和 `.current()`；范围语法、Clone、相等、格式化与迭代共用原来的 Rust 方法体，保持词法引用和独立 Clone 状态。**Rust API 迁移：** 删除 `value::native_range`，改用 `NativeOwnedContext::syntax_constructor("range", vec![start, end])`；`BuiltinDeclaration` 新增 `native_instances` 与 `syntax_constructors` 字段。字节码 v8 编码和版本号不变。
- 修复格式化宏的执行路径：非 Copy 参数按前端规则临时借用，打印后仍可继续使用；解释器、VM 与加载后的字节码行为一致。
- 解释器的栈增长检查同时覆盖表达式求值，避免深递归在进入原生调用时耗尽当前栈段；显式调用深度限制保持有效。

- `PartialOrd<Rhs = Self>` 支持不同类型之间的借用比较，父约束为 `PartialEq<Rhs>`；比较运算符、方法及 UFCS 保留完整 trait 实例，条件 impl 的右操作数参数进入字节码方法表。源码父 trait 现在可写类型参数和模块路径，例如 `trait Ordered<Rhs>: core::cmp::PartialOrd<Rhs> {}`，继承方法、关联投影和 Analyzer 使用相同参数替换。**迁移：** 现有 `PartialOrd` 实现必须同时提供对应的 `PartialEq`；异型泛型比较需写 `T: PartialOrd<U>`。Rust AST 的 `Stmt::Trait.bounds` 和执行层 `TraitType.bounds` 改为 `Vec<Type>`，`equality_contract` 替换为覆盖六种比较的 `comparison_contract`。旧字节码请从源码重编译，未冻结的 v8 格式号不变。

- 单目 `-` / `!` 统一调用 `core::ops::Neg` / `Not`，支持自定义 `Output`、泛型约束、方法调用和 UFCS；有符号整数与浮点实现 Neg，bool 与全部整数实现 Not，解释器、VM 和 Analyzer 共用声明。整数最小值取负仍报溢出，浮点符号保持 IEEE-754 行为。**迁移：** 泛型单目运算须添加 `Neg` / `Not` 约束；整数 `!` 现在是同宽度按位取反，不是条件值取反。原有 `.rilbc` 应从源码重新编译以应用新的 trait 检查；未冻结的 v8 格式号不变。
- 标准库数值类型族支持在导出的 trait impl 上写 `#[rils_instances(...)]`，Rust 实现、语言声明、成员和调用注册仅为选定实例生成；未知实例、重复选择及重叠实现报错。**Rust API 迁移：** 删除 `numeric::negate` 和 `PrimitiveArithmetic::negate`；通过 `native_owned_trait_symbol` 查询 Neg 方法，再使用通用 `call_native_owned_symbol` 调用。
- 修复数值类型别名的关联成员解析：多层别名、导入与重导出可访问 `MIN/MAX/BITS/EPSILON` 等常量，并调用关联函数和 trait 方法；解释器、VM 与加载后的字节码行为一致。Analyzer 使用规范类型提供常量补全、类型信息和关联函数签名。常量不能加 `()` 调用。
- **Rust API 迁移：** 删除数值专用的 `IntegerConstantId`、`FloatConstantId`、常量目录与 `numeric::integer_constant/float_constant`；通过 `rils_builtins::builtin_member(owner, name)` 查询 `Constant` 成员及其类型，使用成员的 `native_symbol` 和通用原生调用入口取值。旧 `BuiltinFunction::IntegerIntrinsic` 改用 `NativeFunction`。新编译的数值常量使用已有原生导入指令，磁盘格式号不变，执行时需要包含对应生成注册的运行时。
- `+ - * / %` 统一使用标准库 `Add/Sub/Mul/Div/Rem<Rhs = Self>` 契约，可自定义右操作数和关联结果 `Output`。原生数值的方法、UFCS 与运算符共享受检方法体；字符串拼接通过消费式 `Add` 实现。整数溢出、除零及浮点特殊值行为保持不变，字节码格式号不变。**迁移：** 泛型减法、乘法、除法和余数函数应声明对应 trait 约束；显式 `string.add` 会消费两侧字符串。
- 修复泛型 impl 中非 receiver 参数的 `Self` 字段推断，以及关联类型值在替换泛型参数前丢失 trait 约束的问题；例如 `impl<T: Mul> Mul for Wrapper<T>` 可以用 `rhs: Self` 和 `type Output = T::Output`。

- 修复跨模块类型别名使借用型方法值绕过引用捕获检查的问题。`let read = value.read` 在 `read` 使用 `&self` 或 `&mut self` 时会捕获局部引用，应遵守已有的引用捕获限制。**迁移：** 使用关联方法值并在调用时显式传入引用，例如 `let read = Type::read; read(&value)`；需要转移 receiver 所有权时，可使用消费式 `self` 方法。
- `Option`、`Result`、tuple 和数组的 Clone 会调用嵌套用户类型的实际 Clone 实现；`VecDeque` 首尾克隆及 Hash/BTree 集合的克隆操作，包括 `HashMap::keys_cloned/values_cloned`，也会分派元素实现。解释器、VM 和加载后的字节码使用相同的回调路径，引用作为克隆值时保留层级和身份。**迁移：** `VecDeque::front_cloned/back_cloned` 现在按声明要求 `T: Clone`，泛型调用者需声明该约束，即使队列为空也不能绕过。Rust 中实现 `NativeCallContext` 的调用方需要实现单层读取、单层共享借用和拥有型迭代器发布接口。自由函数 `clone` 与 trait 方法使用独立的原生符号；此前生成的 `.rilbc`、`.bytes` 和包含旧字节码的 `.rilslib` 应从源码重新编译。
- 共享引用权限诊断现覆盖标准 `Clone::clone`、UFCS 和导入别名，并区分同名固有方法及用户 trait；对用户手写 Clone 按实际方法体检查。字节码编译器在模块级泛型自由函数实例化后复查共享投影和已知逐字段 Clone，诊断保留函数体源码位置，跨文件调用也适用。泛型方法、局部泛型函数和未解析类型仍有静态诊断缺口；解释器对可遍历值保留运行时检查，opaque 标准库值及宿主对象的内部子值尚无统一遍历协议。
- 修复共享引用取出内部 `&mut` 或包含可变引用的聚合值后获得写权限的问题；共享路径可用于读取和共享借用，拥有型不可变 tuple 中的 `&mut` 仍可用于写入，多个可变引用仍可并存。借用模式按匹配源保留共享或可变权限。**迁移：** 通过共享引用取得可写引用的代码应改为共享借用或从可写路径取得引用。未冻结的 v8 新增 `FollowReference` 指令，格式号不变；旧 `.rilbc`、`.bytes` 和包含旧字节码的 `.rilslib` 须从源码重新编译，新产物需要支持该指令的运行时。
- 修复借用 Map 条目直接调用值的方法，以及通过不可变 tuple 中保存的 `&mut T` 修改或再借用子字段；解释器、VM 和加载后的字节码覆盖这些路径。
- **Rust API 迁移：** `rils_execution::value::native_ops::equal` 的返回值由 `bool` 改为 `Result<bool, String>`，调用方需处理缺少注册、比较失败和非 bool 返回值等错误。`Value::try_equal` 对缺少原生相等注册或比较失败返回错误；Rust `PartialEq` 的 `eq` 仍将错误转换为 `false`。
- `Hash` 从标记迁移为 `hash<H: Hasher>(&self, state: &mut H)` 方法；标准库提供 `Hasher` 与 `DefaultHasher`，派生实现按字段调用 Hash。组合类型中的用户泛型 Hash 通过声明驱动的具体实例回调，在解释器、VM 和加载后的字节码中执行。**迁移：** 用户手写的 `impl Hash` 需要实现 `hash`；Rust 侧手工构造 `StructType` / `EnumType` 时需初始化 `trait_instances`，`NativeCallContext` 实现需提供 `mutable_reference`。尚未冻结的 v8 trait 表新增泛型方法实例，格式号不变，旧 `.rilbc`、`.bytes` 及包含旧字节码的 `.rilslib` 需从源码重新编译。
- 满足约束的组合原生值支持标准库 trait 的方法调用，例如 `Option<T>`、tuple 和数组可以使用 `value.hash(&mut state)`；Analyzer 同步提供相应补全和签名。
- HashMap/HashSet 的查找、修改、集合关系与集合运算使用键的 `Hash` 和 `PartialEq`；哈希冲突通过相等比较处理，Map 用相等键替换值时保留原键。相等键必须产生相同哈希；当前后端线性扫描，尚无哈希索引。**Rust API 迁移：** 删除 `NativeKey`、`KeyRegistration`、`NativeRegistry::with_keys`、`KeyQuery`、`KeyPolicy::identity/leaf_identity` 及无上下文的动态键操作；使用标准库声明的集合方法与通用 `NativeCallContext`。`NativeServices::implements` 删除，`MutableAccess::new` 不再接收 services。序列声明中借用元素、共享 `Self` 或返回 `Self` 的方法改用 `#[rils_sequence_context(...)]` 提供受检上下文。旧字节码需从源码重新编译以包含集合回调实例。
- `Eq`、`Hash` 派生支持泛型结构体和枚举，生成带字段 trait 条件的实现；实例化和固定字段继续检查相应约束。
- `Vec<T>`、数组和切片的 `contains` 按声明要求 `T: PartialEq`，逐项调用元素的相等实现，并保留短路、词法借用和比较错误。引用元素按被引用值比较；用户类型和泛型查询应实现或声明 `PartialEq`。**Rust API 迁移：** 移除不再使用的 `storage::ElementQuery` 及 `IndexedView` / `SharedAccess` 的对应 `SequenceSearch` 实现；标准库声明的方法通过通用 `NativeCallContext` 和受检投影执行。
- 标准库新增 `Add<Rhs = Self>` 和 `PartialEq<Rhs = Self>`：用户类型可为加法指定右操作数及 `Output`；`==` 和 `!=` 按 `PartialEq` 分派，默认 `ne` 调用 `eq`，组合值比较逐项调用元素的相等实现。支持结构体和枚举派生 `PartialEq`，`Eq` 要求 `PartialEq`。**迁移：** 用相等运算的用户类型需要实现或派生 `PartialEq`；原有 `#[derive(Eq, Hash)]` 通常需改为 `#[derive(PartialEq, Eq, Hash)]`。相等运算的内部结构比较仍在迁移中。
- **字节码迁移：** 尚未定型的 `.rilbc` v8 编码增加泛型默认类型和带 trait 参数的关联类型投影；此前生成的 v8 文件及包含它们的 `.bytes` / `.rilslib` 需从源码重新编译。Rust 侧手工构造 `GenericParameter`、`Type::Associated` 或 `BuiltinTraitImpl` 时需要补齐新增字段。
- **Rust 调用接口迁移：** `NativeCallContext::invoke_trait` 与 `TraitCallback` 的 trait 参数由字符串改为 `&Type`，以保留泛型实参；`NativeCallContext::equal` 已移除，相等逻辑由标准库调用上下文和注册提供。手工构造 `TraitMethodSelector` 时，其 `trait_name` 字段改为 `Type`。
- 标准库新增 `Ordering`、`PartialOrd` 和 `Ord` 声明；基础类型和用户类型可显式调用比较方法。`BTreeMap`、`BTreeSet` 和 `BinaryHeap` 按声明检查 `Ord` / `Clone` 要求并执行用户实现；比较或克隆出错时，有序集合的结构修改不会部分提交。**Rust API 迁移：** 移除 `HeapElement` 和 `native_heap_key`，自定义 Rust 堆元素直接实现 `Ord`；原生比较通过标准库比较注册和通用调用上下文提供。
- `<`、`<=`、`>`、`>=` 按 `PartialOrd` 分派并借用操作数，支持用户类型和泛型；默认方法对不可比较的值返回 false。**迁移：** 泛型函数使用这些运算符时需要声明 `T: PartialOrd`。

- `#[derive(Eq, Hash)]` 的字段要求由标准库派生声明提供，在共享前端解析字段类型后检查。类型别名、嵌套的原生 sum 和实现相应 trait 的用户类型可作为字段；所有 enum 变体都会检查。解释器、VM 和跨文件编译使用同一约束。**Rust 派生注册迁移：** 手工构造 `NativeDeriveDefinition` 时须增加 `field_traits`（没有字段要求时使用 `&[]`）；标准库声明宏可通过 `#[rils_derive(TraitName, fields(path::Trait))]` 指定要求。
- 模块内可以声明名为 `Option`、`Result` 的用户类型，并在类型标注、泛型 enum 和 `impl` 中使用短名；原生类型可通过 `core::option::Option` / `core::result::Result` 的导入别名同时使用。类型参数数量在共享语义阶段按实际声明检查。**Rust AST 使用方迁移：** parser 不再把这两种类型路径直接转换为 `Type::Option` / `Type::Result`，原始 AST 保留 `Type::Named`；需要语义类型时使用 `DeclarationTypeResolver::resolve` 或前端类型检查结果。磁盘格式和 C ABI 不变。
- 修复模块内用户类型与标准库类型同名时，标准库构造器、函数签名和泛型实参被重新解析到用户类型的问题。例如模块同时声明 `HashMap` 并导入标准库 `HashMap as NativeMap`，现在 `NativeMap::<i32, i32>::new()`、类型别名、嵌套泛型和构造器函数值均保留标准库身份；解释器、VM 与加载后的字节码行为一致，trait 约束继续检查。类型显示名称和字节码格式不变。
- 修复保存函数值或接收函数参数后，局部引用被误报为闭包捕获的问题。`RefCell::<i32>::borrow_mut` 等关联方法保存为函数值后可在同一作用域接收引用返回；外部用户函数和返回的闭包同样不会捕获保存它们的作用域。局部函数声明保留环境时仍禁止在被保留的作用域引入引用，同时补齐父作用域、分支及循环中的捕获检查，引用仍不能逃逸。
- 修复标准库类型与模块内用户类型同名时的方法误分派：直接调用、方法函数值和绑定方法按解析后的完整 owner 身份选择实现，trait 限定调用同时保留 trait 身份。覆盖导入别名和跨文件调用，避免将标准库 `HashMap` 传入用户 `HashMap` 方法后触发字段类型错误。
- 字节码支持将具有原生入口的标准库关联方法作为函数值保存、传参和返回，例如 `let query = HashMap::<i32, i32>::get_cloned`。类型别名、泛型实例、共享/可变/消费式 receiver、回调和结果布局沿用声明；签名无法具体化时在原方法路径报告错误。解释器、VM 与加载后的字节码通过对照验证，磁盘格式和 C ABI 不变。

- 修复嵌套模块中的类型别名、struct、enum、trait 和模块遮蔽外层同名声明时被解释器误报重复定义的问题；当前作用域内重复声明仍报错。函数签名与 enum 穷尽检查保留模块身份，避免同名模块调用取得根模块签名、同名 enum 的变体集合相互覆盖。Analyzer 的别名详情按声明位置区分并复用共享类型展开，同名别名可有不同的泛型参数数量。

- 修复标准库泛型类型别名的关联调用推断：`type Scores<K> = HashMap<K, i32>` 后可由标注推断 `Scores::new()`，`Scores::get_cloned(&map, &key).unwrap()` 与显式类型参数调用保留具体结果类型；多层别名、导入和方法约束使用相同规则。固定类型参数仍参与检查，字节码格式和 C ABI 不变。

- HashMap/HashSet 的 `Eq + Hash` 与复制操作的 `Clone` 条件统一来自标准库方法声明，Analyzer、解释器和字节码入口在调用或绑定方法时检查。空的浮点键集合现在可以构造、查询长度、清空及迭代，实际键操作仍会被拒绝；嵌套键与用户 trait 保留完整声明身份。**迁移：** 泛型键操作增加 `K: Eq + Hash`（Set 使用 `T`）；`get_cloned`、`keys_cloned`、`values_cloned` 及集合代数操作声明对应参数的 `Clone`，不能依赖运行时空分支绕过约束。未改变存储、C ABI 或字节码格式。

- 格式化检查使用标准库声明的能力规则与共享 trait 身份；不同模块的同名 `Debug`、与内建集合同名的用户类型不能冒充标准能力，泛型方法体同时检查 impl 和方法的 bound。Formatter 与派生 Debug 在解释器、VM 和加载后的字节码中共用标准库实现，保留嵌套 native 方法、词法引用和脚本回调错误的源码范围。
  **Rust API 迁移：** `FormatterBuffer` 从 `rils_stdlib::stdlib::fmt` 导入；原 `rils_execution::formatting::formatter_value` 改为 `fmt::context::native_formatter` 后通过 `runtime_builtins::publish_native` 发布，`buffer_from_value` 改用 `runtime_builtins::read_native` 与 `NativeRead::with_rust::<Formatter, _>` 借用读取。`receiver_reference` 移至 `runtime_builtins`；删除 `format_ok`，调用声明方法取得其结果。新增通用 `NativeCallContext` 和 `#[rils_context(...)]` 声明入口；Rils 语法、C ABI 和字节码格式不变。
  `format_arguments_with` 现在保留 renderer 的错误类型 `E: From<String>`；无法推断错误类型或显式指定泛型的调用应使用 `format_arguments_with::<_, String>(...)`，需要保留回调错误上下文的调用使用自身错误类型。

- **Rust 派生注册 API 迁移：** `NativeDeriveDefinition::expand` 回调改为接收 `(&Stmt, &[Stmt])`，第二项为尚未展开的词法作用域；手写注册回调应增加该参数，`#[rils_derive(...)]` 的单参数函数由宏自动适配。裸 `rils_syntax::parse` 不再隐式提供 Debug 派生；需要标准库派生时使用 `rils_frontend::parse`，或向语法解析入口传入标准库派生注册表。Rils 源码的 `#[derive(Debug)]` 用法及格式化行为保持不变。
- 标准库结构体固有方法保留 impl 与方法的类型参数约束；隐藏存储后端通过 `#[rils_where(...)]` 显式声明语言侧条件，共享前端从生成声明读取并检查。`Cell<T>::get()` 的 `T: Copy` 现在由 Analyzer、解释器和字节码编译入口提前检查，类型别名及限定调用使用相同规则。**迁移：** 泛型读取函数需增加 `T: Copy`；非 Copy 值使用 `replace` 取出，不能等待执行到 `get` 才处理错误。Rils 语法、字节码格式和 C ABI 不变。

- trait 默认方法在项目模块加载后统一展开，支持跨文件导入别名与重导出；默认方法保留定义模块的函数和类型解析环境，显式实现仍优先。修复 `impl api::Trait for Type` 把模块前缀误报为未定义类型的问题，Analyzer 保留路径各段的符号身份。解释器、VM 和字节码加载使用相同展开结果，字节码格式和 C ABI 不变。
  **Rust AST API 迁移：** 手工构造 `ImplMethod` 时，普通方法设置 `definition_module: None`；`TypeReference` 增加当前段的累计 `path` 与 `is_qualifier`。使用 `CompilationSession` 组装多文件语法后，分析前调用 `prepare_project`；现有文件加载入口已自动调用。

- 泛型函数现在可以通过子 trait bound 调用父 trait 的方法和关联函数；菱形继承按声明身份去重，解释器、VM 与加载后的字节码使用相同调用目标。修复同一文件中跨模块同名 trait 干扰默认方法展开及父约束解析的问题，Analyzer 同步推断借用泛型 receiver 的返回类型。显式嵌套关联类型投影保留内层错误诊断。**迁移：** 未调用的泛型函数也会拒绝不同父 trait 的同名方法歧义，应使用限定 trait 路径；字节码格式和 C ABI 不变。

- 修复跨模块同名 trait 干扰 impl 契约检查的问题。trait、类型别名和重导出统一按实际声明解析，参数与返回类型在各自声明模块内归一化；同名但不同来源的类型不能冒充契约类型。缺失方法或父 trait 的诊断指向 impl 所在文件，重复 impl 通过别名和重导出仍会被识别。不改变字节码格式或 C ABI。

- 泛型函数、方法和类型别名中的关联投影先根据声明的 bound 保留 trait 身份，再进行具体实例化；支持父 trait 的关联类型、跨模块 trait 别名及显式限定。解释器、VM 与字节码加载后的执行保持一致。**迁移：** 未使用的泛型声明也会检查关联投影，缺少约束时补上提供该关联类型的 bound，多个 bound 声明同名项时使用 `<T as Trait>::Item`。字节码编码和 C ABI 不变。

- 同名 trait 方法按具体 receiver 的实现约束筛选，签名推断、调用目标和解释器绑定保持一致。支持 receiver、类型别名和显式泛型 owner 路径；固有方法优先，多个可用候选继续报告歧义。具体关联类型投影复用约束查询，无可用实现时不再回退到解释器的名义类型表；不改变字节码编码或 C ABI。

- 开放 `impl<T: Copy> Copy for Holder<T>` 与泛型 struct/enum 的 `#[derive(Clone, Copy)]`。约束、父 trait 和全部字段共同决定具体实例是否可复制，未活动 enum 分支及未出现在字段中的受约束参数也参与检查。解释器、VM 和加载后的字节码保持相同 Copy 策略；复用现有 trait 表，不改变磁盘编码或 C ABI。**迁移：** 泛型函数体重复读取参数时须增加 `T: Copy`，或改用引用/显式 Clone，不能依赖实际传入整数来绕过声明约束。Rust 手工构造 `StructType` / `EnumType` 时增加 `copy_policy: Default::default()`，保留原有显式名义标记语义。

- 开放 `impl<T: Trait> OtherTrait for Holder<T>` 条件实现；前端、泛型实例化和解释器共用保留完整 trait 类型参数的约束查询。关联类型只从满足条件的实现解析，字节码不为条件不成立的实例生成方法入口。重叠实现继续报错，递归约束设有终止检查；用户 blanket impl、`where` 和特化仍不支持。

- 泛型 impl 的关联函数、receiver 方法、绑定方法值与 UFCS 调用接入编译期实例化；共享声明解析具体关联类型投影，泛型 trait/迭代入口按具体类型登记。Iterator 默认适配函数按实际 receiver 实例化，支持 Range 与用户泛型迭代器。两组显式 owner/方法类型参数仍未开放。

- 泛型自由函数和模块函数支持显式 `function::<T>()` 与泛型函数值，并在进入函数体前绑定实参或预期返回类型；字节码按具体类型缓存函数实例，支持递归及泛型体内关联/UFCS 调用。无法推断类型、约束不满足或实例化无法收敛时给出源码诊断。值布局、C ABI 和字节码格式保持不变。
- `bool::default()`、`char::default()`、`<() as Default>::default()` 及类型和 trait 别名统一调用标准库的真实 Rust Default，分别返回 false、空字符和 unit，保留原有类型与原生存储。嵌套 tuple、数组和派生字段复用同一入口，字节码导入验证拒绝错误类型见证。
- `Option::default()` 支持由上下文或显式泛型指定元素类型，也支持 UFCS、类型和 trait 别名；调用标准库的真实 Rust Default 返回 None，不要求元素实现 Default。嵌套数组、tuple 和派生字段使用同一入口，原生构造与字节码验证拒绝不完整或同名 nominal 类型见证。
- 全部整数宽度与 `f32`、`f64` 的 `default()` 支持关联调用、UFCS、类型和 trait 别名，统一执行标准库类型族的 Rust Default 方法；返回值保留具体类型与 Copy 能力，浮点默认为正零。tuple、数组与派生字段复用同一调用，原生构造和字节码验证拒绝缺失或不匹配的类型见证。
- `string::default()` 及其 UFCS、类型别名和 trait 导入别名统一调用标准库的真实 Rust Default；tuple、数组与派生字段逐项构造独立的非 Copy 字符串。修复字符串类型别名的关联调用与返回类型身份，原生导入验证拒绝同名 nominal 类型、错误参数和未确定的结果类型。
- **Rust 声明 API 迁移：** 删除 `rils_execution::value::BuiltinType` 枚举，`Declaration::BuiltinType` 改为直接持有 `Type`。原 `BuiltinType::Integer(kind)`、`BuiltinType::Float(kind)` 分别改为 `Type::Integer(kind)`、`Type::Float(kind)`，对应构造和模式匹配一并更新；新增的字符串声明直接使用 `Type::String`。C ABI 和字节码格式不变。
- VecDeque、BinaryHeap、BTreeMap 和 BTreeSet 新增空集合 `Default`，与 Vec、HashMap、HashSet 一样不要求元素实现 Default；tuple、数组及派生 Default 的字段可递归调用用户 Default，每个数组元素独立构造。
- 修复类型别名关联 `default()` 的声明身份与泛型实参解析，支持具体别名、泛型别名及模块限定路径；用户类型即使与标准库集合同名，也必须使用自身的 Default 实现，不能获得标准库空集合默认值。
- 修复用户同名 `clone`、`is_ok`、`is_err` 等函数被标准库名字规则误判参数或返回类型的问题；直接调用和导入别名统一使用实际声明签名，标准函数的导入别名可正确编译为字节码。
- 递归类型检查按完整模块路径解析字段：用户 struct 与 Box、Vec 等标准库容器同名时仍检查无限内联递归，不再混淆不同模块的同名类型与标准库容器。
- **全局解包函数迁移：** 删除 `unwrap(value)`、`unwrap_or(value, default)` 及其标准库重导出，改用 `value.unwrap()`、`value.unwrap_or(default)`。Option/Result 按真实声明身份解析方法，不再把不匹配的原生符号重定向到另一个枚举；关联方法通过声明和 receiver 类型推导泛型。
- 解释器、VM 与重新加载的字节码统一支持 `Option::unwrap(value)`、`Result::map(value, callback)` 等类型限定方法；`Vec::pop(&mut values)` 等调用保留泛型返回类型。标准库重导出路径与简写类型使用同一身份，修复嵌套 `Option<core::rc::Rc<T>>` 在 VM 中的布局不匹配。
- 标准库声明支持 `#[rils_native(opaque, Rust类型路径)]`：Box/Rc/Weak 的布局和拥有型、共享借用、Option 返回转换由声明生成，执行原标准库方法体；间接布局按需解析，支持递归类型。删除 Rust 辅助模块 `rc::native_storage`，改用标准库 `Rc` / `Weak` 的方法和生成的原生注册。Weak 新增显式 Clone。
- 原生 opaque 值穿过 Option、tuple 和集合后保留子值的自定义类型与方法注册，消费式取出不隐式克隆非 Copy 负载。
- 原生字段赋值、引用写回与单值存储替换在成功后、旧负载析构前发布新增类型注册；借用冲突导致的失败不再提前修改字段所有者的声明上下文。
- **Rust 单值存储 API 迁移：** Cell/RefCell 通过 `#[rils_storage(slot(T), Rust类型路径)]` 使用统一标准库方法体；删除 `cell::native_storage`、ErasedCell/ErasedRefCell 及 `ReferenceValue::new_dynamic_cell`，执行调用改用声明生成的原生符号。Rust 默认后端构造需用 `Cell::<T>::new(...)` / `RefCell::<T>::new(...)` 显式选择后端，仅标注结果类型不足以完成推断；定制后端使用 `with_storage` 和 `Slot*` 能力。Rils 调用语法不变，词法投影允许多个可变引用，替换操作统一检查存活子引用，`Cell::get` 继续按运行时 Copy 策略检查。
- **Rust 声明 API 迁移：** `BuiltinDeclaration` 新增 `trait_impls`；手写声明需提供该字段，无实现时填 `&[]`。内建 trait 能力统一从声明读取，数值类型声明由现有类型族生成，补齐 Range、集合及迭代器的查询一致性。
- **Rust 声明目录 API 迁移：** 标准库声明与原生调用入口从同一份导出集合自动汇集。`native_definitions` 下逐类型、逐函数的手写子模块及单个 `DECLARATION` 别名移除，Rust 调用方改用 `builtin(path)` 或遍历 `native_definitions::DECLARATIONS`；数值族的 intrinsic 元数据入口保留。`BUILTINS` 改为单一静态声明表，保证跨 crate 查询的声明身份一致；`builtin_stdlib!` 的主表声明改为 `pub static BUILTINS;`，模块与源码目录仍使用后续的 `pub const BUILTIN_MODULES, BUILTIN_SOURCES;`。
- Iterator 适配器的返回声明统一使用实际的 `Iter<T>`，类型推导直接读取 `Item` 关联类型；仅有同名 `next` 方法不再被当作实现 Iterator。格式化 trait 的签名按声明身份校验，保留标准库别名支持，拒绝不相关的同名类型。
- **Rust 格式化注册 API 迁移：** `FormatRegistration { matches, format }` 改为 `FormatRegistration::view(matches, format)`；格式化回调及 `FormatChild` 的 `bool` 参数改为 `&rils_syntax::format::FormatSpec`，子值 visitor 改为借用的 `dyn Fn`，允许保留声明上下文。叶子可通过 `leaf::<T, Policy>()` 或 `projected::<Wrapper, T, Policy>()` 共用借用格式化策略，使用 `with_type` 限定声明类型。标准库数值、字符串、Option/Result 和 Vec 统一使用此注册，内建标量描述符不再重复注册 `Display::fmt`；直接格式化改用 `Value` 的 Display/Debug 或 `formatting::format_value`，自定义 native 方法注册保留。
- 修复格式化同时使用符号、进制前缀和补零时的位置，例如 `format!("{:+#08x}", 15u8)` 返回 `+0x0000f`；占位符拼接、对齐和补零规则统一由标准库提供，解释器与 VM 共用。

- 自定义 native 值进入组合存储后，Display 保留原描述符方法；字段引用和容器内递归格式化不再退回占位符或底层 Rust 负载的默认文本。

- 删除 Rust 辅助入口 `value::native_ops::display`；统一通过 `Value` 的 Display/Debug 或 `formatting::format_value` 使用标准库格式化注册和自定义声明上下文。

- 集合空构造的泛型推断统一读取共享声明，补齐 VecDeque、BinaryHeap 由后续成员调用推断元素类型的行为；模块内与内建集合同名的用户类型按自身关联函数签名推断。

- 修复向原生集合或字段写入自定义 native 值后丢失方法注册的问题；后续克隆、移除和引用访问保留注册信息，同名但不兼容的注册在写入前报错。

- 标准库声明宏支持 `#[rils_storage(sequence((K, V)), Rust类型路径)]`，可声明多个语言类型参数及显式条目布局；支持 tuple 嵌套与重排，每个语言参数必须恰好出现一次。Map/Set 的构造、查询、修改、集合运算和迭代现通过存储协议执行标准库方法体，借用条目按声明投影并保留参数身份。

- **Rust API 迁移：** HashMap、BTreeMap、HashSet、BTreeSet 新增可省略的存储后端参数；默认后端构造可能需要显式类型参数或结果类型标注。删除 `rils_stdlib::native_collections` 的 Map/Set 辅助接口，改用集合的 `with_storage` 和 `rils_stdlib::storage` 协议。集合 `iter` 等借用方法使用普通借用调用入口；直接调用原生符号的代码应按 `requires_owned_native_call` 选择入口。Rils 集合 API、物理存储布局、C ABI 和字节码格式不变。

- 标准库声明宏新增 `#[rils_param(语言类型)]`，允许存储后端参数类型投影为语言签名；`Vec::from` 保留 `[T; N]` 签名并执行统一标准库方法体。Vec、VecDeque、BinaryHeap 的构造及 BinaryHeap 全部操作接入存储后端。Rust 调用默认后端构造时可能需写 `Vec::<T>::new()` / `Vec::<T>::from(...)`，或标注结果类型；VecDeque、BinaryHeap 同理。旧 `native_collections::queue` 辅助接口删除，改用标准库集合的 `with_storage` 及存储协议。

- 标准库 Rust `VecDeque<T>` 支持可省略的存储后端参数，Rils API 和 `VecDequeIntoIter<T>` 类型保持不变。Rust 辅助接口 `clone_front_with` / `clone_back_with` 已移除，定制克隆后端改用 `SequenceClone` 与 `VecDeque::with_storage`。

- 标准库声明宏支持存储后端泛型 trait impl，以及关联类型上的 `#[rils_associated(语言类型)]`：Rust 实现可使用 `S::IntoIter`，生成的 Rils 声明仍为 `Iterator<T>`。Vec 和数组的消费式迭代据此统一执行标准库方法体；默认 Rust Vec API、脚本签名、存储布局和字节码格式不变。

- 标准库 Rust `Vec<T>` 新增可省略的存储后端参数；Rils 声明仍为 `Vec<T>`。删除 `Vec::from_storage` 和 `DynamicValueRef::with_sequence_storage`：查询改用 `Vec::<(), _>::with_storage(view.indexed()?)`，或直接通过索引视图观察元素。声明宏用 `#[rils_storage(sequence, Rust类型路径)]` 标记实现专用参数，数组和 Vec 查询均执行标准库方法体；脚本语法及存储布局不变。

- Rust 原生存储 API 收拢访问边界：`with_sequence_item` 回调改为接收 `DynamicValueRef`；新增 `DynamicValueRef::indexed()` 提供数组和序列的长度及元素视图。`take_all_sequence_items` 改为 `drain_sequence`，返回拥有型 `OwnedElements` 游标，逐项返回 `Result<DynamicValue, String>`。物理布局、脚本 API、C ABI 和字节码格式不变。

- Rust 声明 API 删除 `BuiltinType::Vec/HashMap/HashSet`；这些集合统一使用 `Declaration::StructType`，类型参数和成员信息来自共享内建声明。依赖旧变体的宿主代码应读取结构体声明及其名称。

- 修复嵌套数值引用的方法解析，以及未标注 Range Clone、完整路径 `Rc::new` 的类型推导；三类调用不再需要额外类型标注来绕过字节码编译失败。

- 消费式绑定方法可保存到局部变量或 tuple 后调用；持有非 Copy receiver 的 callable 不再隐式 Copy，也不能通过 Clone 共享该 receiver，VM 调用时移交绑定参数。带负载 enum 的 tuple 变体可作为构造函数值保存、调用，并支持字节码导出后加载执行。

- Rust 执行层 `ReferenceValue::read()` 现在只复制 Copy 值；非 Copy 值返回错误，不再隐式克隆字符串、集合元素或从 RefCell 取出共享负载。原先用于观察的调用请迁移到 `Value::with_ref` / `with_native_view`，需要副本时显式调用 Clone，需要修改字段时使用引用投影写回。删除未使用的 `dynamic_sequence::borrowed_item` / `borrowed_item_with_codec` 与执行层 `runtime_layouts::clone_borrowed_element` 快照辅助函数。

- 修复深层集合字段调用 `.clone()` 时误读非 Copy receiver 的问题；Clone 按标准库声明借用原 place，保留用户自定义 Clone 的分派，并与 VM 及加载后的字节码行为一致。

- 借用值的字面量模式匹配、Display/Debug 和 Formatter 缓冲区读取直接访问原生存储，移除临时 Value 快照与临时绑定槽位。格式化保留原槽位访问保护，不调用 receiver 的 Clone；嵌套引用和字段中保存的引用支持原生方法查找。两后端的格式化 trait 调用沿引用链取得目标引用，修复 `&&T` 的派生 Debug 调用报类型不匹配。

- 修复空集合初始化的类型回传、完整路径集合构造、Iterator 默认方法泛型推导及字节码回调签名保留；文件系统字符串列表使用注册负载，嵌套引用的 Option 查询保留原存储。
- 迭代器声明、默认方法和原生返回值统一使用 `Iter<T>`，Analyzer 同步显示默认方法及具体返回类型。迁移期间显式使用内部 `OwnedIterator<T>` 的 Rust 类型描述应改为 `Iter<T>`，已有字节码请从源码重新编译；`BytecodeFunctionValue` 构造现在需要提供 `signature: Type`。

- 解释器对引用 receiver 的内建、数值和宿主方法查找不再先复制原值；整数方法桥接可读取原生组合叶子及嵌套引用，宿主方法保留实际宿主声明身份。

- 原生迭代器字段支持直接调用 `nth`、`count` 等 Iterator 默认方法；方法查找不再复制 receiver，借用调用更新原迭代状态，消费式调用移走对应字段。

- 组合值显式 Clone 支持嵌套的自定义原生叶子，使用容器保留的原始方法注册；拒绝返回错误类型或不同注册身份的 Clone 结果，失败时释放已生成的克隆负载。解释器默认 Clone 以共享引用调用，避免因组合类型能力判断不完整而先移动原变量。

- 原生 Iterator 存入聚合字段后，`next` 可通过可变投影直接推进原迭代器；投影叶子的显式 Clone 调用原注册方法并保留原生类型描述符。

- 修复字符串生成迭代器的运行时类型与标准库声明不一致的问题：返回值保留 `Iter<T>`，不再标记为内部 `OwnedIterator<T>`。

- RefCell 非 Copy 读取保留用户类型声明，RefCell 借用及集合借用迭代器创建不再依赖调用上下文；来源与声明信息由原始 receiver 保留。

- 修复原生 BinaryHeap 在结构借用未释放时执行 `pop` 可能先交换元素再报错的问题；现在在修改前拒绝，失败调用保留原堆内容和顺序。

- **破坏性 Rust API 调整：** 删除 `Value::as_vec/as_option/as_result`、`dynamic_sequence::view_vec/copy_items`、`dynamic_option::view` 和 `dynamic_result::view`。迁移到 `Value::with_native_view`，通过序列索引、Option 标签/子布局、变体标签/负载借用观察，不隐式 Clone；需要转移负载时使用消费式接口。删除整数、浮点及字符串专用的 Option 快照桥接，借用与拥有型 sum 共用标签检查，C ABI 和字节码编码不变。

- **破坏性 Rust API 调整：** 删除 Value 的标量 `as_bool/as_char/as_string/as_i*/as_u*/as_f*`；改用 `with_ref::<T, _>(callback)` 借用或 `get_cloned::<T>() -> Result<T, String>` 显式复制。通用读取遵循标准库宿主映射，可访问独立 Native、组合 Dynamic 叶子及词法引用；类型不匹配返回错误。整数/浮点的宿主映射、原生构造和回调转换由同一类型族声明生成，删除执行层重复维护的表。`RilsHostType` 原导出路径保留，协议定义归标准库所有。

- **破坏性 Rust API 调整：** 删除 `Value::from_char/from_string/from_bool/from_i*/from_u*/from_f*` 和 `Value::unit()`。标量构造函数 `rils::value::native_*` 直接返回 `NativeObject`；使用 `Value::from(native_char('界'))` 或 `.into()` 接入统一运行时值。`Value` 实现 `From<NativeObject>`、`From<DynamicObject>`、`From<Rc<HostObject>>`，保留三类存储外壳和读取接口。原有 `native_*` 调用方若需要 Value，也须显式转换；C ABI 和字节码编码不变。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除七种类型和模块声明的 `Value` 分支，声明改由 `Declaration` 与共享声明表持有；`Value` 仅保留 Native/Dynamic/HostObject。**迁移：** 类型查询使用 `Environment::get_declaration`，模块导入和名称解析使用 `binding`，`get`/`slot` 仅访问运行时值；声明不能作为值存入变量或容器。函数及构造器继续使用 callable。C ABI 和字节码编码不变。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除 `Value::Function/BytecodeFunction/NativeFunction/HostFunction/HostBoundMethod/BuiltinFunction/VariantConstructor/BoundMethod/BuiltinBoundMethod/TraitMethodSelector`。函数和绑定目标统一存入原生 callable 句柄，独立值及容器共用表示，保留目标身份、具体上下文签名和捕获引用来源；解释器与 VM 保留各自执行路径。**迁移：** 使用 `Value::from_callable(Rc<T>)`，以 `as_callable::<T>()` 读取目标，消费式分发使用 `into_callable::<T>()`；失败的消费式类型检查返回原值。NativeFunction 和 BuiltinFunction 也由 Rc 持有。C ABI、字节码编码与语言调用规则不变。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除 `Value::Reference`，引用句柄在独立值与组合容器中共用 Dynamic 原生叶子布局。**迁移：** 构造使用 `Value::from_reference(Rc<ReferenceValue>)`，读取句柄使用 `as_reference()`；不能再匹配旧枚举分支。解释器/VM 的解引用、方法 receiver、字段投影、借用模式与宿主视图同步切换。Copy 复制租约而非被引用负载，保留别名写入、局部引用逃逸检查和最后一个租约释放后的移动行为。C ABI、字节码编码和语言引用规则不变。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除 `Value::OwnedIterator/BorrowedIndexedIterator/BytecodeIterator`，迭代器统一使用 Native 注册。删除 `OwnedIteratorValue::from_items` 与 Value 元素缓存；Rust 调用方改用 `OwnedIteratorValue::from_native(elements, item_layout, codec)?`，再经 `Value::from_owned_iterator` 构造，通过原生 `Iterator::next` 操作推进。完整元素布局在创建时提供，空及耗尽后的 Option 保留类型和 Native 描述符；非 Copy 元素直接移动，提前结束析构剩余元素，组合存储保留引用来源。VM 脚本迭代器仍执行对应字节码函数；C ABI 和字节码编码不变。

- 删除旧 `Value::VecDeque/BinaryHeap/HashMap/BTreeMap/HashSet/BTreeSet` 及旧 Map/Set 借用迭代器；六种集合的构造、修改、查询、引用和迭代统一使用原生布局。集合字段移出、Option 返回值、克隆查询迭代器及集合运算保留用户声明，不依赖原调用环境。**Rust API 迁移：** 删除 `FieldSlot`、`HashKey/KeyIdentity`、旧集合结构与空容器提升接口；使用 `NativeOwnedContext::empty_collection` 提供完整类型，通过布局视图和原生引用访问元素。未带类型的原始 `new` 调用明确报错；C ABI 和字节码编码不变。
- 修复 VM 中 `for` 循环体的局部引用未在作用域结束时释放，导致循环后无法移动原生集合的问题；正常结束及 break/continue 复用块清理。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除 `Value::Tuple/Array/Vec`、`IndexedStorage` 及对应的旧构造、字段/索引引用、迭代、赋值、比较、键和编解码分支。tuple/数组/Vec 只使用原生布局；标准库字符串 Vec 输出也直接写入原生序列。空集合构造从调用处取得完整类型，覆盖嵌套参数、字段、引用/函数值元素和泛型调用帧；布局错误直接返回，不再回退。Vec 查询由过程宏调用标准库 Rust 方法体，借用原序列分配，不复制元素。**迁移：** tuple/数组使用 `TypedStorageContext::construct_tuple/construct_array`；空 Vec 使用 `NativeOwnedContext::empty_collection` 并提供完整 `Vec<T>`；字段和数组投影使用 `NativeInstancePlace`，Vec 元素引用使用原生索引接口，不能继续构造或匹配旧变体。剩余旧 Rust 测试仍在迁移，C ABI、v8 编码和版本号不变。

- **破坏性 Rust API 调整（Value 迁移中间态）：** 删除旧 `Value` 的 17 个数据变体：Unit、Bool、Char、剩余整数/浮点变体及 Option/Result。标量统一使用 Native，sum 统一使用 Dynamic；数值运算、范围、格式化、堆比较、类型检查、宿主读取和两种执行后端不再经旧标量升降转换。Vec/VecDeque/BinaryHeap、拥有型迭代器与 Formatter 的 sum 返回路径改用原生布局；原生序列输出直接移动子布局并保留声明上下文。删除旧 sum 约束、比较、键、模式和名义类型恢复路径，以及 `dynamic_option::Construction/construct/supports/view_any`。**迁移：** 用 `native_unit()`、`native_bool()`、`native_*()` 返回 NativeObject，再用 `Value::from(...)` 构造标量，以 `is_unit()`、`as_bool()`、`as_*()` 读取，不能继续匹配旧变体；Option/Result 使用 `TypedStorageContext::construct_option/construct_result` 和原生视图/消费式读取。尚未迁移的旧 Rust 测试会编译失败，当前分支不是全量验证完成的发布状态；剩余旧集合和执行值分类继续迁移。C ABI、v8 编码及版本号不变。

- 兼容 HashMap/BTreeMap 的 `insert/get_cloned/remove`、BTreeMap 的首尾键查询和 BTreeSet 的首尾查询直接返回原生 Option。集合保留输出布局及声明，删除至空、清空和显式克隆后仍保留完整类型；非 Clone 负载可通过替换/删除移动，Clone 接口仍要求显式能力。布局或声明冲突在修改条目前报错。修复生成的 `len/is_empty/clear` 入口遗漏兼容集合转发的问题。**Rust API 迁移：** 这些返回值改为 `Value::Dynamic`，使用布局视图或 `dynamic_option::take_owned()`；手工构造兼容 Map/Set 时增加 `option_storage: Default::default()`。`TypedStorageContext::construct_option()` 可从负载保留自定义 Native 描述符。旧集合存储、其他容器返回值及旧 Value 变体继续迁移；C ABI、v8 编码和版本号不变。

- 兼容 HashMap/BTreeMap 的拥有型迭代条目直接移入原生 tuple，不再创建旧字段槽位；条目声明和布局在清空来源前验证，迭代仍按需移动，提前结束正确析构。自定义 Native 负载保留原描述符、方法和子值访问注册，组合后的引用来源、活动引用及部分 move 检查继续生效，Copy 仍须显式注册。**Rust API 迁移：** 拥有型 Map 迭代条目现返回 `Value::Dynamic`，使用布局视图或 `NativeInstancePlace` 访问字段，不能仅匹配 `Value::Tuple`。集合自身的兼容存储仍在迁移；C ABI、v8 编码与版本号不变。

- `rils_value` 新增注册原生负载与动态组合布局之间的拥有型转换：`NativeType::layout_handle()`、`NativeObject::into_dynamic()`、`NativeType::from_dynamic()`，以及用于保留操作注册的 `descriptor_handle()`。`NativeType::new::<T>()` 自动注册 T 的布局和转换，非 Clone 负载可以移入组合存储再取回；Copy 仍须显式注册，失败返回原所有者。组合调用方须保留并传递描述符上下文；兼容 Map 的条目现已接入这套桥。现有语言语义、C ABI、v8 编码及版本号不变。

- 整数方法的复合返回值统一通过类型化原生构造器生成：`overflowing_*` 不再重建旧 tuple 字段槽位，`try_from` 不再创建旧 `Value::Result`，checked 方法的 Option 也复用相同构造入口。覆盖全部 12 种整数类型；tuple 的 Copy 副本独立，`Result<T, string>` 的 Copy 判定包含非活动的 string 分支。**Rust API 迁移：** 直接调用整数 intrinsic 得到的 tuple/Result 现为 `Value::Dynamic`，应通过布局视图、`NativeInstancePlace` 或 `dynamic_result::take_owned()` 读取，不能仅匹配旧枚举变体。C ABI、v8 编码及版本号不变。

- tuple、数组字面量及内建默认值在解释器和 VM 中直接按完整类型构造原生布局，不再先创建旧 `Value::Tuple` / `Value::Array`；空数组保留元素类型，无法推断时明确报错。嵌套数组和 tuple 的数值推导保留上下文约束；解释器分析复用已注册宿主函数的签名，宿主返回值可直接参与组合布局构造；Copy 仍要求字段能力及用户显式实现。**迁移：** Rust 宿主通过布局视图或 `NativeInstancePlace` 读取构造结果；`TypedStorageContext::construct_array()` 接收完整数组类型及拥有型元素。实验性 v8 的 `BuildTuple` / `BuildArray` / `BuildRepeatArray` 新增类型操作数，旧 `.rilbc` / `.bytes` / `.rilslib` 内字节码须重新编译，格式号仍为 8。兼容集合返回值和旧枚举变体继续迁移，C ABI 与版本号不变。

- 原生定长数组从 Option/Result、集合或字段取出后保留原生布局，不再重建 `Value::Array` 和字段槽位。两种后端支持原生索引、赋值、词法引用、查询、借用迭代、消费式迭代及 `Vec::from(array)`；非 Copy 元素不能通过索引移出，消费式迭代按需移动且提前结束正确析构。空数组保留元素及其依赖声明，原生 `[T; 0]` 的 Copy 也要求 T 为 Copy；`[T; N]` 参数及 slice 类型检查读取布局见证。**Rust API 迁移：** 数组解码结果改为 `Value::Dynamic`，宿主应使用布局视图或 `NativeInstancePlace`；新建原生数组布局使用 `DynamicLayout::array(item_layout, length)`，以保留空数组的 Copy 策略。旧数组/tuple 构造与兼容集合返回路径继续迁移，C ABI、v8 编码和版本号不变。

- 原生 tuple 从 Option/Result 解包、序列取出或字段移出后保留布局、声明身份及原生负载，不再拆回旧字段槽位；解释器的嵌套 tuple 字段投影复用原生所有权 place，支持部分 move、恢复和引用写回；中间字段为引用时保留来源句柄并继续访问原对象。Copy 副本独立，用户类型仍须显式实现 Copy。**Rust API 迁移：** `NativeRecordCodec::from_native()` 及原生字段消费返回的 tuple 现为 `Value::Dynamic`，应使用布局视图或 `NativeInstancePlace` 读取，不能仅匹配 `Value::Tuple`。旧 tuple 构造、数组解码与兼容集合返回路径继续迁移；C ABI、v8 编码和版本号不变。

- 借用迭代器的 `next()` 返回值直接构造原生 `Option`，原生与兼容 Map 的借用条目直接构造原生引用 tuple；`Some`/`None` 保留完整引用类型，未知类型在推进迭代器前报错。返回值复制仅复制引用句柄，原集合租约持续到最后一个引用释放。引用的运行时类型读取与匹配改为检查借用视图，不再要求被引用值支持 Clone。**Rust API 迁移：** 借用 Map 迭代条目及借用迭代器的 `next` 标准库调用结果现为 `Value::Dynamic`，宿主应按布局读取，不再匹配 `Value::Tuple` / `Value::Option`；新增 `TypedStorageContext::construct_tuple` 直接构造原生 tuple。 独立原生 tuple/array 保留稳定所有者，VM 字段访问复用原生所有权 place，Copy 后字段修改互不影响。拥有型集合返回值及旧快照解码接口仍在迁移，C ABI、v8 编码和版本号不变。

- 旧 Map/Set 方法及借用迭代器创建改为在原始 receiver guard 内执行，不再通过 `ReferenceValue::read()` / `import_receiver()` 构造 receiver 快照；集合运算同时保护两个输入来源，嵌套索引与 Map value receiver 保留来源访问约束。条目和类型元数据访问冲突返回错误；Map 删除在修改前检查返回类型元数据。旧 HashMap/HashSet 的修改入口补齐 `&mut self` 校验，宿主直接调用这些入口需传入可变引用。旧集合存储与显式 Clone 接口仍保留，C ABI、v8 编码及版本号不变。

- 旧 Map/Set 的借用迭代器与键、值、元素引用仅保存 `Rc<KeyIdentity>`，定位缓存不再额外持有键负载；读取仍访问原条目，借用 guard 继续阻止结构修改和消费。迭代器创建和 Map 值快照读取遇到条目访问冲突时返回错误。**Rust API 迁移：** `ReferenceValue::new_map_key/new_map_value/new_set_item` 的键参数以及借用集合迭代器的 `keys` 元素改为 `Rc<KeyIdentity>`；从已有键调用 `key.identity()`，或用 `Rc::new(KeyIdentity::from_value(...)?)` 构造查询身份。移除未受检的 `MapCollection::contains_key/value` 和 `SetCollection::contains`，直接查找应持有 `entries.try_borrow()` guard 并用 `&KeyIdentity` 查询。旧集合存储仍保留，C ABI、v8 编码与版本号不变。

- 旧 HashMap/HashSet/BTreeMap/BTreeSet 的拥有型插入直接移动键和值，支持非 Clone 负载；原生插入也拒绝共享非 Copy 输入的隐式复制。显式集合 Clone 与集合运算在复制处创建独立键，消费式迭代在取出条目前拒绝共享非 Copy 键。显示直接借用键负载，键投影的快照读取使用真实存储条目。**Rust API 迁移：** 新增 `HashKey::from_owned_value(value, expected, ordered)`；`to_value()`、`into_value()` 改为返回 `Result<Value, String>`，调用方须处理错误。需要独立副本时显式调用 `HashKey::clone_owned()`；`Clone::clone` 仅复制句柄，不能据此消费非 Copy 键。旧集合存储仍在迁移；C ABI、v8 编码和版本号不变。

- 旧 HashMap/HashSet/BTreeMap/BTreeSet 的查询改为借用提取标准库注册的键身份，`contains`、`get_cloned`、`remove` 不再复制查询负载，支持非 Clone 查询值。身份保留整数宽度、容器种类、名义类型及非活动分支的泛型参数；无法补全类型时明确报错。**Rust API 迁移：** `HashKey` 从公开 enum 改为不透明键对象，删除 `StructuralKey`；原 `HashKey::I32(n)` 等构造改用 `HashKey::from_value(&Value::from_i32(n))`，借用读取使用 `with_ref()`。直接操作旧集合时，可用 `KeyIdentity::from_value(value, Some(&key_type), ordered)` 配合 `get`/`contains`/`remove`，无需构造拥有型键。旧键构造和显式快照接口仍在迁移；C ABI、v8 编码和版本号不变。

- 旧 HashMap/HashSet/BTreeMap/BTreeSet 的消费式迭代器直接移出键；独占字符串保留原缓冲区，复合键保留原生负载与完整类型，非 Clone map value 不经复制。部分 move 的 Map 在转移条目前报错，集合访问冲突返回错误而非 panic；失败保留原条目。Rust API、C ABI 和 v8 编码不变。

- 旧 HashMap/HashSet/BTreeMap/BTreeSet 的键、值和元素投影已接入共享借用读取，比较、原生查询与 `RilsValue::with_ref()` 不再通过 `ReferenceValue::read()` 重建快照；读取期间保留集合 guard，冲突访问、已 move 值及失效条目明确报错。原生组合投影保留布局及名义类型声明，`Eq + Hash` 与显式 Copy 规则不变。**Rust API 迁移：** 键负载保留原生表示；`HashKey` 当前的构造与查询方式见上方迁移说明。`RilsHostType` 新增有默认实现的 `with_leaf_ref()`，原始标量与包装标量的借用映射复用该入口。旧 Value 集合存储、拥有型快照接口继续迁移；C ABI、v8 编码和版本号不变。

- HashMap/HashSet/BTreeMap/BTreeSet 的原生键查询直接读取借用视图，移除 `HashKey → Value → native` 快照转换；`get_cloned` 只复制返回值，查询不要求键实现 Clone，仍检查完整类型与用户类型的 `Eq + Hash`。BinaryHeap 的原生比较也直接读取注册的键身份。**Rust API 迁移：** `KeyRegistration::key` 改为接收 `&NativeLeafRef`，新增必填 `ordered` 能力标志；使用受检的 `with_rust` 读取负载。基础键注册由标准库声明自动收集；自建 `NativeRegistry` 也须显式注册整数等基础键。键身份仍可持有字符串和复合身份数据，并非零分配哈希。旧 Value 变体及旧集合存储接口继续迁移；C ABI、v8 编码和版本号不变。

- 原生 Option/Result、用户记录、enum 和 Vec 的相等比较直接借用活动负载与字段，不再解码为旧 `Value` 快照；`Vec::contains` 借用元素和查询参数，支持非 Copy、非 Clone 记录。数值比较注册从标准库声明自动收集，包装标量与组合中的原始标量通过安全的借用映射比较，保留浮点 NaN 与正负零规则。缺少原生比较注册、已移出字段及冲突访问通过解释器与 VM 的源码位置报告。Rust 宿主可用 `Value::try_equal()` 获取比较错误，`PartialEq` 兼容接口仍将失败表示为 false。旧 Option/Result 变体及宿主快照读取接口继续迁移；C ABI、字节码编码和版本号不变。

- 原生 Option/Result、用户记录和 Vec 的 Display/Debug 直接读取借用视图，不再为了输出复制负载；嵌套非 Clone 字段可正常显示，Debug 中的字符串保留引号。基础数值、字符串和 Vec 的格式化由标准库注册并自动收集。模式绑定和 sum 哈希键保留原生存储与完整泛型类型。**Rust API 迁移：** 删除 `Value::materialize_native_sum()` 及 `dynamic_option::materialize()` / `dynamic_result::materialize()`；读取分支和借用 payload 使用 `value::sum::branch()` / `borrow_payload()`，消费 payload 使用 `dynamic_option::take_owned()` / `dynamic_result::take_owned()`。旧 Option/Result 变体及其他借用适配仍在迁移；字节码编码和版本号不变。

- Option/Result 回调方法从导出签名生成拥有型桥接并调用标准库方法体，移除按方法名分派和旧 sum 快照；回调参数与结果按所有权传递，覆盖非 Clone 用户类型、泛型函数、词法引用和自由函数回调。未执行回调的分支仍保留完整输出类型和声明；缺失布局直接报错。修复回调签名中的数值约束及泛型实参推导。**Rust API 迁移：** `NativeCallback` 的参数从 `&[Value]` 改为 `Vec<Value>`；`call_native_symbol_with_callback()` 接收拥有型参数、新增 `NativeOwnedContext` 和可选返回类型见证，泛型 sum 结果须传入完整类型。字节码 native import 保存经推导的回调返回类型；旧实验性 v8 字节码需重新编译，编码、格式号、C ABI 和版本号不变。

- Option/Result 的普通消费式方法由过程宏根据签名生成拥有型转换，直接执行标准库方法体；移除运行时按方法名手写的 sum 分派及其旧值快照。`take/replace` 通过可变原生视图访问局部、结构体字段及集合元素，移动非 Clone 负载；整体替换保留借用记录，有存活子引用或负载已部分移出时失败并保留目标。`unwrap/expect` 等失败分支由宏从原方法体生成可失败实现，保留错误消息和源码位置。**Rust API 迁移：** 这些方法统一使用 `call_native_owned_symbol(symbol, Vec<Value>, &NativeOwnedContext)`；借用切片入口不再隐式复制消费式参数。可变 sum receiver 必须引用原生存储，宿主应先通过 `TypedStorageContext::construct_option()` 构造。标签查询仍支持借用入口。全局 `unwrap/unwrap_or` 从声明生成 `CallNative`，旧字节码需重新编译；IO/FS 返回值及错误 path 直接构造原生 sum 并保留声明，原生返回验证保留具体泛型与所有权。回调桥接及旧 Option/Result 变体继续迁移；源码接口、C ABI、版本号和 v8 编码不变。

- `Ok` / `Err` 在解释器与 VM 中按完整 `Result<T, E>` 直接构造原生布局并消费负载，不再先创建旧 `Value::Result`。前端从返回声明、if/match 分支、泛型实参和 `?` 上下文补齐两侧类型；未标注返回类型的函数也向 VM 传入推断出的返回类型。限定标准库路径和 `use` 别名保留 sum 构造器身份，Analyzer 使用共享声明提供签名。非活动分支的类型或布局缺失同样报错。**迁移：** 无上下文的 `Ok(value)` / `Err(error)` 需提供完整 `Result<T, E>` 标注；实验性 v8 的操作码 32/33 在目标和源寄存器后新增完整 `Type`，旧字节码及包含它的 `.bytes` / `.rilslib` 需重新编译，格式号仍为 8。Rust 的 HIR/MIR `ResultOk/ResultErr` / `BuildResultOk/BuildResultErr` 新增必选 `result_type`，`ResolvedCall` 新增 `SumConstructor` 分支；宿主构造复用 `TypedStorageContext::construct_result()`。旧 Option/Result 变体及剩余适配器继续迁移；C ABI 和版本号不变。

- `Some`、`None` 和 Option 的默认值直接使用具体元素类型与可见声明构造原生布局；未解析类型或缺失布局明确报错，不再回退为旧 `Value::Option`。共享前端为嵌套 `Some/Ok/Err` 构造表达式保留完整预期类型，数组、分支和方法实参可补齐元素类型；独立 `None` 或 `is_none(None)` 需添加具体类型标注。泛型函数在分配布局前替换调用帧绑定；函数保留定义时的类型检查结果，跨多次 `eval` 或返回闭包调用仍使用原类型。标准 Iterator 默认方法按导出签名分析和缓存，执行 trait 中的原方法体。拥有型 `Option::or/xor` 和 `Result::ok/err` 复用类型化构造器，保留非 Clone 用户负载及局部引用。**迁移：** 实验性 v8 的 `BuildOptionNone` 改为必选元素 `Type`，`BuildOptionSome` 新增元素 `Type`；旧 `.rilbc` / `.bytes` / `.rilslib` 内字节码需从源码重新编译，格式号仍为 8。Rust 的 `NativeFunctionBody::RustOwned` 回调新增 `&NativeOwnedContext` 与 `Option<&Type>` 参数；借助上下文和结果类型调用 `TypedStorageContext::construct_option()`。直接构造 `UserFunction` 时须填写新增的 `typeck_results`：有 `semantic_expression_ids` 的函数应保存对应分析结果的 `Rc`，无需表达式类型表的宿主函数可用 `None`。旧 Option/Result 变体及部分适配器继续迁移；C ABI 与版本号不变。

- 原生 Option/Result 的 `?`、拥有型模式、回调返回解构和格式化结果检查不再还原成旧 sum 包装；嵌套字段解码也保留原生布局、具体泛型与用户声明身份。模式先确认整条分支匹配，再转移非 Copy 负载；`?` 按目标返回声明构造 Err，允许成功分支类型改变。`is_some/is_none/is_ok/is_err` 的生成桥接只读取标签，非 Clone 负载也可查询。**Rust API 迁移：** 删除 `value::owned_sum::materialize()`；消费式读取使用 `dynamic_option::take_owned()` / `dynamic_result::take_owned()`，类型化构造使用 `TypedStorageContext::construct_option()` / `construct_result()`，借用读取优先使用 `RilsValue::with_native_view()`。`NativeRecordCodec::from_native()` 返回的 Option/Result 也保持原生表示。旧 sum 构造变体与部分借用快照适配仍在迁移；C ABI、版本号和 v8 编码不变。

- 原生宿主 enum 保留完整 Manifest 契约身份（整数宽度、discriminant、flags 和变体名称），相同契约重新构造的值可移入当前执行上下文；不同契约不能混用。VM 在执行前校验字节码中的宿主 enum 形状并链接已安装契约，方法和 trait 表仍属于各自执行声明。Rust 直接构造 `EnumType` 时须填写新增的 `host_definition`，脚本类型使用 `None`；宿主 enum 使用共享 `host_declarations::enum_definition()`。该身份在进程内链接，不改变 v8 编码或 C ABI。

- **破坏性 Rust API 调整：** 删除旧 `Value::Struct` / `Value::Enum`、`StructInstance`、`EnumInstance`、`EnumPayload`、`StructFields`、旧记录字段引用构造函数及 `TypedStorageContext::compose_nominal()`。用户实例构造、字段读写、模式、格式化与哈希统一使用原生布局；编解码保留声明身份、具体泛型和显式 Copy 策略，拒绝同名但身份冲突的声明。**迁移：** Rust 宿主使用 `TypedStorageContext::construct_record()` / `construct_tuple_variant()` / `construct_unit_variant()` 创建实例，提供完整具体 `Type` 及拥有型字段；读取使用 `RilsValue::field()` / `with_native_view()`，字段 move/恢复/引用使用 `NativeInstancePlace`。Rils 源码语义、C ABI、版本号和实验性 v8 编码未改变。

- 普通 struct 和 enum 的 unit/tuple/record 构造直接按完整实例类型分配原生布局并移入字段，不再创建临时 `Value::Struct` / `Value::Enum`；标准 IO 错误及宿主 enum 也使用共享构造器。外层类型标注可传入嵌套记录、enum 和 Option/Result 构造，泛型参数即使未出现在字段中仍保留在类型身份中；未解析的构造类型报错。调用帧及返回闭包保留从实参确定的泛型类型，参数 move 后仍能构造相应实例；Copy 继续要求用户显式实现。**迁移：** 实验性 v8 的三类用户构造指令新增实例 `Type` 操作数，旧 `.rilbc` / `.bytes` / `.rilslib` 内字节码应从源码重新编译，格式号仍为 8；Rust 直接构造 `BytecodeFunctionValue` 时须填写新增的 `type_bindings`（普通函数用 `Default::default()`）。C ABI 和版本号不变；旧 Struct/Enum 变体的移除见上项。

- 原生 Option/Result 的借用模式直接读取活动分支标签并投影原负载，涵盖嵌套 sum、泛型 struct/enum、集合及局部引用；负载无需 Clone。绑定保留原对象与词法来源，子引用存活期间禁止替换父容器，退出作用域后恢复替换。小型 Copy 容器按需转移到共享存储，不复制数据；活动 sum 负载写回复用检查路径，允许同一位置存在多个可变引用，拒绝共享非 Copy 输入及有后代引用的父负载替换。解释器、VM 与加载后的字节码采用相同语义；C ABI、版本号和 v8 编码不变。

- 普通用户 enum 的独立存储和泛型实例已接入原生布局，包括 unit、tuple、record 变体及方法 receiver。借用模式保留原变体字段的 bytes 所有者；拥有型模式先确认整条分支匹配成功再移动字段。泛型构造与模式绑定按实际声明替换类型参数，显式泛型 unit 变体也保留具体类型。Debug、结构相等和哈希键支持原生 enum，VM 的模式绑定引用在分支结束、break/continue 跳转及临时匹配结果被丢弃时释放；宿主 enum discriminant 与 raw flags 转换入口支持原生变体。Copy 仍要求显式实现，并检查所有变体的字段。**Rust API 迁移：** 宿主不能再以仅匹配 `Value::Enum` 的方式读取脚本 enum；请使用 `RilsValue::with_native_view()`、活动变体标签及其字段视图。临时兼容构造与旧实例变体已移除，借用 Option/Result 模式迁移见上项；C ABI、版本号和未冻结的 v8 格式号不变。

- 普通用户 struct 的独立存储、泛型实例、嵌套字段 move/恢复、方法 receiver 与 record 模式已接入原生布局；借用 record 模式绑定保留原字段身份，原生集合字段的方法及借用迭代器直接访问原对象。Copy 继续要求显式实现，不依据字段自动授予。Rust 宿主应使用 `RilsValue` 或原生视图读取记录，避免仅匹配旧 `Value::Struct`；独立 enum 的原生存储见上项，临时兼容构造值与旧实例变体已移除。未冻结的 v8 类型表新增 opaque struct 标签以保留标准库声明属性，已有 `.rilbc` / `.bytes` 需重新编译；格式号仍为 8，C ABI 与版本号未变。

- **破坏性所有权语义修正：** 用户 struct/enum 不再依据字段自动获得 Copy；必须显式 `impl Copy` 或 `#[derive(Copy)]`，并实现父 trait `Clone`；用户类型的 `Clone` bound 与 `.clone()` 也要求相应声明，通用的 `clone(&value)` 仍可显式复制拥有型值。检查覆盖所有 enum 变体及嵌套类型，空类型与 unit 变体也不例外。迁移重复使用同一值的源码时，可为符合条件的类型添加 `#[derive(Clone, Copy)]`，或使用引用/显式 Clone。Copy 声明进入现有字节码 trait 表，加载验证拒绝无效声明；未冻结的 v8 格式号不变，已有字节码应重新编译。

- Rust 宿主的 `RilsValue::field()`、`struct_name()` 和 `field_name()` 现可读取带声明上下文的原生用户记录及其引用，保留原 bytes 所有者，避免解码中间记录。`with_ref` / `get_cloned` 可读取原生组合字段内的整数与浮点叶子，`into_owned` 按实际叶子布局移出拥有型标量；已有 `RilsHostType` 实现无需增加必选方法。独立 enum 也已接入原生存储，旧实例变体与临时兼容构造已移除；本项未改变 C ABI。

- 宿主类型声明已贯通原生组合存储与构造上下文，涵盖 Option/Result、空集合、Box/Rc、Cell/RefCell、回调及嵌套记录。Rust 使用 `Engine::register_host_contract_types()` / `BytecodeHost::register_host_contract()` 安装 Manifest 类型，C API 冻结契约时自动登记；自定义 Rust 类型可向 VM 共享声明并保留其非 Copy 策略。宿主 enum 与 raw flags 使用同一变体声明，基类组合值保留实际宿主身份。**破坏性 Rust API / 类型身份调整：** `NativeOwnedContext` 新增 `hosts` 字段，已有字面量可补 `..Default::default()`，或改用 `from_environment()`；`register_native_type("host", "Item")` 的类型名改为 `host::Item`，签名与类型名比较应使用完整路径。读取组合结果应使用原生视图或 `as_option()` / `as_result()`。C ABI、版本号和 v8 编码未变；旧 flags 字节码需重新编译。

- **破坏性 Rust 存储表示调整：** 引用与函数值可参与原生组合存储，覆盖 Option/Result、Vec 和泛型记录字段；Copy 保留词法租约、函数身份与闭包捕获状态，作用域检查直接遍历存活的原生字段。修复绑定方法和 VM 函数捕获中的引用来源检查，禁止将局部 receiver 引用通过函数值返回。Rust 宿主读取这些组合值时应使用 `RilsValue::with_native_view()` 或 `Value::as_option()` / `as_result()`，避免仅匹配旧枚举变体。脚本语法、C ABI 与 v8 编码不变。

- 修复原生容器中嵌套 struct、tuple、array 与 Vec 字段引用的写回：RefCell 与借用迭代器现保留原对象和完整路径，参数及固有/trait 方法 receiver 复用同一引用。类型查询不再为读取声明复制原生记录；非 Copy 值不能借字段读取被隐式复制。同一位置允许多个可变引用，仍有后代引用时禁止替换父字段。脚本语法、C ABI 与 v8 字节码编码不变。

- 直接表达式、if/match 分支和嵌套元组/数组的 Option/Result 结果现使用前端推导的具体类型提升原生存储，无需先存入局部绑定。Rust 宿主读取这些结果时应使用 `RilsValue::with_native_view()`，避免仅匹配旧 `Value::Option` / `Value::Result`。解释器与 VM 共用消费式布局转换；普通标量的直接调用路径不增加转换指令。**字节码扩展：** 未冻结的 v8 增加 `ApplyStorage`（操作码 47），携带源/目标寄存器及类型声明，加载验证拒绝无效索引与类型；格式号仍为 v8。新产物需要更新运行时后再加载，已有源码重新编译即可获得新存储行为。

- 整体元组/数组替换和引用写回现在递归保留内部 Option/Result 的原生声明；整个负载或字段 move 后重新赋值也复用原布局，转换按所有权移动非 Clone 内容。**破坏性 Rust API 变更：** `value::storage::native_declaration` 与 `constrain_assignment` 的声明参数由动态类型句柄改为不含负载的 `NativeDeclaration`；底层宿主代码应通过 `native_declaration(&value)` 获取声明，使用 `rils_type()` 读取其类型。脚本语法和字节码编码不变。

- **破坏性类型身份调整：** 解释器中模块内 struct/enum 的 `type_of`、默认显示和 Rust 声明元数据现在保留完整路径，与 VM 一致，例如 `model::Item`。比较短类型名或保存显示快照的代码需改用完整路径。模块类型未被 `use` 导入时，其声明和私有字段仍可参与内部原生布局解析；不同模块的同名类型互不覆盖，公开透明别名与 trait/UFCS 调用保留声明身份。源码可见性规则和字节码 v8 编码不变。

- 修复编译路径对私有类型的检查：跨模块直接构造私有 struct/enum、或在显式类型标注中命名私有类型，现在由共享前端拒绝并给出源码位置。需要导出的类型应声明为 `pub`，或提供合法的公开类型别名；私有字段类型仍可用于内部布局。

- 未显式标注的局部绑定现在使用前端推导类型提升原生存储，覆盖布局可解析的用户类型 Option/Result 和嵌套元组/数组；move 后重新赋值保留原生声明。HIR 经现有 `InitLocal` 类型字段传递推导结果，v8 编码不变。Rust 宿主读取这类绑定的结果时应使用 `RilsValue::with_native_view()` 或 `Value::as_option()` / `as_result()`，避免仅匹配旧 Option/Result 变体。

- 类型化元组/数组初始化、具体泛型参数与返回值现在递归提升内部用户类型的 Option/Result，支持跨模块透明别名，按所有权移动非 Clone 内容。VM 数组构造复用共享的递归类型合并规则，Ok/Err 和 Some/None 分支与解释器保持一致；字节码 v8 编码不变。

- **破坏性 Rust API 变更：** `FieldSlot` 独立保存原生声明，不再支持结构体字面量构造；改用 `FieldSlot::new(type_annotation, value)`，替换负载使用 `FieldSlot::assign(value)`。原先的 `Value::constrain_assignment` 辅助方法已移除，赋值通过目标槽位执行。

- 共享前端保留跨模块类型声明身份，并在函数参数、返回值、局部声明和 struct/enum 字段进入 HIR 前展开透明类型别名。跨模块 Option/Result 字段替换及直接赋值 `None` 使用正确的具体布局；支持链式泛型别名和多文件模块。Analyzer 的类型诊断和字段导航使用同一身份，类型提示仍显示简洁名称。字节码 v8 编码未变。

- 已使用原生布局的 Option/Result 在局部变量、字段、元组/数组元素替换及可变引用写回时保留布局和注册操作；局部变量、字段及元组/数组元素 move 后重新赋值仍保留声明见证，转换失败保留槽位原值。非 Clone 用户负载通过消费式编码移动，避免赋值后退回旧的 Option/Result 表示。字节码格式未变。

- 函数声明中的具体 `Option<T>` / `Result<T, E>` 返回值现使用组合原生布局，包括从实参推断泛型后的 `None` / `Err`。`?`、`match`、回调组合器、格式化 trait 和用户迭代器按所有权消费返回负载，支持非 Clone 的用户 struct/enum 及跨模块返回。**破坏性字节码变更：** functions 表新增可选参数类型和返回类型；此前生成的实验性 v8 `.rilbc` 必须从源码重新编译，格式号仍保持 v8。直接匹配 Rust `Value::Option` / `Value::Result` 的宿主代码应使用 `RilsValue::with_native_view()`。

- **破坏性 Rust API 变更：** 类型化局部绑定、记录字段、tuple enum 字段和可从实参推断具体类型的函数参数中的 `Option<用户类型>`、`Result<用户类型, E>` 现按具体声明使用动态原生布局。宿主若直接匹配旧 `Value::Option` / `Value::Result`，应改用不透明 `RilsValue` 的 `with_native_view()` 借用字段；消费式方法会移动原生子负载。脚本语法和 v8 字节码格式未变。

- **破坏性变更：** `Vec::new()` 等零参数泛型集合构造在用户代码中必须有可确定的泛型参数；使用 `let values: Vec<i32> = Vec::new();` 或 `Vec::<i32>::new()`。原先先创建未知类型集合、再通过后续 `push` / `insert` 推断类型的写法会在编译时报错。类型可解析时，构造调用直接创建原生存储。

- **破坏性变更：** 借用的数组及 `&[T]` 不再接受消费式 `into_iter()`；保留元素所有权时改用 `iter()`，需要移出元素时对拥有型数组调用 `into_iter()`。标准库定义移除了过渡性的 `#[rils_indexed_view]` 标记及 `BuiltinMember::indexed_view` 字段；数组与切片可用的方法现在根据 receiver 和 trait 签名判定。

- `Type::method(receiver, ...)` 现在与 `receiver.method(...)`、`Trait::method(receiver, ...)` 一样支持脚本固有方法和唯一的 trait 方法；原生 `Vec` 等容器也可通过类型路径调用实例方法。多个 trait 的同名方法会在静态检查时报歧义，类型路径需显式传入 receiver。

- `Option` / `Result` 的消费式方法现在直接移出非 Copy 的原生泛型负载；`Option::take/replace` 也会写回原生存储。`Result::ok/err` 可将 `Vec<string>` 等值移入返回的 `Option`。

- **破坏性 Rust API 变更：** 移除标准库定义中的 `#[rils_import(...)]` 与 `BuiltinMember::runtime_import`。`Vec::new/from`、`HashMap::new`、`HashSet::new` 现在通过声明生成的原生符号调用；扩展标准库时请使用 `#[export_rils]` 并提供对应的原生转换。引用这些旧导入的实验性 v8 字节码需从源码重新编译。

- **破坏性 Rust API 变更：** 移除 `BuiltinId`、`builtin_ids.toml`、`builtin_id!` 和 `#[rils_legacy_id]`。标准库数值方法及容器方法统一按导出声明中的规范符号调用；嵌入端若直接使用旧 ID 类型或宏，请改用声明的 `native_symbol` / `IntrinsicDeclaration::symbol`。包含旧数字调用的实验性 v8 字节码需从源码重新编译；格式版本暂不变。

- `HashMap`、`HashSet`、`BTreeMap` 与 `BTreeSet` 的所有方法现由标准库导出的原生符号分派，相关旧数字 ID 已移除。使用这些 ID 的实验性 v8 字节码需从源码重新编译。

- `Iterator::next(&mut iterator)` 和 `Clone::clone(&value)` 等 trait 路径调用现可编译为字节码；标准库原生方法通过 trait 导出符号分派，用户类型调用其对应的 trait 实现。覆盖拥有型、借用型及 `Range<T>` 迭代器。

- **破坏性字节码变更：** 标准库调用（包括 `Clone`）和数值 intrinsic 统一使用符号原生导入；整数关联函数的目标宽度随符号保存，字节码验证器校验路径与签名。旧 `CallRuntime` / `CallIntrinsic` 操作码已移除。包含这些指令的实验性 v8 `.rilbc` 文件必须从源码重新编译；格式版本暂保持 v8。

- **破坏性变更：** `VecDeque<T>`、`BinaryHeap<T>`、`BTreeSet<T>` 与 `HashSet<T>` 的 `into_iter()` 现在分别返回 `VecDequeIntoIter<T>`、`BinaryHeapIntoIter<T>`、`BTreeSetIntoIter<T>` 和 `HashSetIntoIter<T>`，直接接管各自的 Rust 容器迭代器。显式标注旧 `Iter<T>` 的代码请改用对应具体类型；依赖推断的 `for` 无需修改。

- **破坏性变更：** `HashMap<K, V>` 与 `BTreeMap<K, V>` 的消费式迭代器分别改为 `HashMapIntoIter<K, V>` 和 `BTreeMapIntoIter<K, V>`，直接接管 Map 存储并逐项移出键值对。显式写过旧 `OwnedIterator<(K, V)>` 类型的代码请改用对应具体类型；依赖类型推断的 `for` 和 `.into_iter()` 无需修改。

- `Vec<T>` 的消费式迭代和原生容器迭代直接接管原有元素存储，不再为遍历复制到新的 `VecDeque`；字符串的 `chars/bytes/lines/split` 改为按需产生元素。

- `VecDeque<T>` 和 `BinaryHeap<T>` 现在支持消费式 `into_iter()` 与 `for`；队列按队首到队尾遍历，堆的遍历顺序不保证排序。`Iterator` 声明不再重复包含 `into_iter`，迭代器仍通过 `IntoIterator` 的 blanket 关系获得该方法。

- `BinaryHeap<T>` 的实例方法改为从标准库定义生成的原生符号调用；`push` 现在消费字符串等非 Copy 元素，并保持原有最大堆排序结果。

- `VecDeque<T>` 的实例方法改为从标准库定义生成的原生符号调用；`push_front`、`push_back` 可直接移入 `Box<Node>` 等递归用户值，并从两端取回。

- `Vec<T>::push` 和 `insert` 现在直接移入原生元素；`Vec<Box<Node>>` 及 `Vec<Node>` 中的递归用户类型可在解释器、VM 和字节码重载后正确存取。

- 内建 `Box<T>` 现在从 Rust 定义导出 `Box::new(value)` 与消费式 `into_inner()`；`Box::<T>::new(value)` 和由实参推导的 `Box::new(value)` 均可用。原生拥有型调用桥保留泛型实参所有权，支持字符串、组合值及递归用户类型，在解释器、VM 和字节码重载后保持一致。迁移：将旧的 `Box { value }` 改为 `Box::new(value)`，取出值时使用 `into_inner()`。

- **破坏性变更：** 原生包装类型的私有字段不再允许用结构体字面量构造，内建 `Box<T>` 的 `Box { value: ... }` 写法现会报错。

- 非 Copy 组合值的原生 Clone 改为按布局递归处理 `Option`、`Result`、record 和序列；`Result<Option<string>, string>` 现在可使用原生布局。`VecDeque<Option<string>>` 的端点克隆与原生 `Option` 复合子值读取不再把整个容器转换为旧 `Value`。删除借用能力的 `can_read_element` 预判；实际读取按具体布局和叶子注册执行。
- Rust 宿主结果句柄新增 `with_native_view`，可在回调内沿布局读取非 Copy 泛型组合值及原生序列元素引用，无需先转换为拥有型 `Value`。视图提供 record 字段、`Option` 子值、带标签变体和序列元素投影；视图借用受回调范围约束。
- 类型化空 `Vec<T>` 现可对可解析布局的非 Copy 复合元素使用原生序列，已验证 `Option<string>`、`Result<string, string>`、元组及嵌套 `Vec<string>`。`push`、`pop`、`remove`、消费式迭代和元素替换在解释器与 VM 中保持一致；索引引用与借用迭代可建立并阻止借用期间的结构性修改。内部解引用非 Copy 复合元素仍需通用借用视图。
- **破坏性 Rust API 更新：** `eval`、`Engine::eval` / `eval_file` 及 `BytecodeModule::execute` / `call` 系列现在返回 `RilsValue` 句柄。宿主代码将原先对返回 `Value` 的读取改为 `with_ref::<T, _>(...)`、`get_cloned::<T>()` 或 `into_owned::<T>()`；移出失败时错误中保留原句柄。类型化访问覆盖基础标量和字符串；脚本结构体可用 `field(index)` 取得字段引用句柄。动态组合类型的视图和用户类型映射尚待补齐；C ABI 未改变。
- 类型化空 `Vec<string>` 也改用原生序列负载；字符串元素可通过 `&` / `&mut` 索引引用及 `iter()` 访问，`push`、`pop`、`extend` 和拥有型迭代可直接使用原生序列。读取借用的字符串会在现有 `Value` 接口边界克隆文本；直接按索引移出非 Copy 字符串仍会报错。Rust 宿主使用 `Value::as_vec()` 读取新旧表示。
- 具体元素布局为 Copy 的 `Vec<T>` 类型化空构造现在使用原生序列负载；索引引用、常用方法、借用与拥有型迭代、`for` 和 `extend` 在解释器与 VM 中均可使用。元素引用持有容器句柄及索引，读写时只短暂借用 Rust 负载；有活动元素引用或迭代器时，结构性修改会报错。Rust 宿主若直接匹配 `Value::Vec`，需改用 `Value::as_vec()` 或同时处理 `Value::Dynamic`；无法解析布局的 Vec 仍使用旧表示。
- `char` 字面量、默认值和字符串字符迭代结果现使用内联原生负载；解释器、VM、集合键及 C ABI 保留原有字符语义与编码。Rust 宿主若直接匹配脚本产出的 `Value::Char`，需改用 `Value::as_char()`；可用 `Value::from_char()` 构造原生字符，旧变体继续作为输入被接受。
- 具体类型的 `Result<T, E>` 在两个分支均有可解析的原生布局时，可在类型化绑定中使用动态带标签负载；覆盖基础标量、`string` 和嵌套负载。解释器、VM、重载字节码、模式匹配与方法调用保持一致。Rust 宿主应通过 `Value::as_result()` 读取新旧表示；直接匹配 `Value::Result` 的代码需同时处理 `Value::Dynamic`。无法解析布局的子类型仍保留旧表示。

- `Option<T>` 的原生布局现可递归容纳布尔、字符及已有标准库容器布局，例如 `Option<VecDeque<i32>>`、`Option<BinaryHeap<string>>` 和 `Option<HashSet<i32>>`；嵌套 `Some` / `None` 在解释器、VM 与重新加载的字节码中一致。Rust 宿主若直接匹配这些值的 `Value::Option`，需改用 `Value::as_option()` 或同时处理 `Value::Dynamic`。用户定义子类型仍走旧表示。
- 带具体标准库元素布局的 `VecDeque<T>` / `BinaryHeap<T>` 类型化局部绑定现在使用动态原生序列负载；解释器、VM 和重新加载的字节码保持一致。Rust 宿主若直接匹配 `Value::VecDeque` / `Value::BinaryHeap`，需同时处理 `Value::Dynamic`；其余构造上下文和无法解析布局的元素仍使用旧变体。常用读写方法直接访问原生负载，支持 Clone 的组合元素端点克隆及容器克隆按布局递归处理。未冻结的 v8 `InitLocal` 编码已增加可选声明类型，旧 `.rilbc` 文件须重新编译；格式号不变。
- 标准库全部整数宽度的字面量、默认值、算术及方法结果现使用内联原生负载；旧数值 `Value` 变体仍可作为 Rust 宿主输入。宿主读取运行结果应使用相应的 `Value::as_i16()` / `as_u32()` 等方法，构造时使用 `Value::from_i16()` / `from_u32()` 等方法。C ABI 整数标签和实验性 v8 字节码编码不变。
- `f32`、`f64` 的字面量、默认值、运算结果和标准库方法结果改用内联原生负载；Rust 宿主若匹配返回值中的 `Value::F32` / `Value::F64`，需改用 `Value::as_f32()` / `Value::as_f64()`。旧变体仍可作为输入，C ABI 浮点标签和实验性 v8 字节码编码不变。
- Rust 运行时移除旧 `Value::I32` 变体；宿主代码改用 `Value::from_i32(...)` 构造、`Value::as_i32()` 读取。`i32` 运算与范围构造直接使用原生负载；Rils 脚本语义、C ABI 整数标签和实验性 v8 字节码编码不变。
- Rust 运行时移除旧 `Value::I8` 变体；宿主代码改用 `Value::from_i8(...)` 构造、`Value::as_i8()` 读取。`i8` 运算与范围构造直接使用原生负载；Rils 脚本语义、C ABI 整数标签和实验性 v8 字节码编码不变。
- Rust 运行时移除旧 `Value::String` 变体；宿主代码改用 `Value::from_string(...)` 构造，用 `Value::as_string()` 读取。Rils 脚本语义、C ABI 字符串标签和实验性 v8 字节码字符串编码不变。
- 用户结构体字段的字节码 place 现以类型表索引和字段声明索引表示，加载验证会拒绝越界索引，执行时也检查接收对象的类型。解释器和 VM 的结构体字段槽位已按声明顺序存放，字段引用直接定位索引；脚本语义不变。未冻结的 v8 `.rilbc` 增加索引投影标签，旧文件的按名投影仍可读取。
- `rils_value` 新增用户结构体组合布局：Rust 宿主可从 `DynamicLayout::record` 的字段声明计算偏移，并用 `DynamicValue::record`、字段访问与移动入口操作嵌套负载。`rils_execution::value::record_layout::RecordLayoutResolver` 可从已有结构体声明解析具体泛型实例的布局。脚本结构体的运行时表示尚未切换，脚本行为不变。
- `Some(value)` 的原生 `Option<T>` 构造现在消耗子值；`Some(string)` 在普通调用中直接移动标准库字符串负载，不再为存入 `Option<string>` 复制文本。不支持原生布局的子值会原样返回给旧表示路径。Rust 宿主若直接调用 `rils_execution::value::dynamic_option::construct`，需传入 `Option<Value>` 并处理 `Construction::{Native, Unsupported}`；借用来源须自行明确复制或 Clone。
- 字符串标准库的 `find` / `rfind` 与 `strip_prefix` / `strip_suffix` 现在返回原生布局的 `Option<usize>` 或 `Option<string>`；Rust 宿主直接匹配旧 `Value::Option` 时改用 `Value::as_option()`。
- 整数标准库的 `checked_add`、`checked_sub` 等返回 `Option<T>` 的方法现在直接返回原生布局；Rust 宿主应通过 `Value::as_option()` 读取，脚本调用方式不变。
- `Option<T>` 的原生子值转换现在由标准库数值类型声明生成，覆盖全部整数与 `f32`、`f64`；`Some`、带类型的 `None` 和 `is_some` / `is_none` 在解释器、VM 及重新加载的字节码中一致。Rust 宿主直接匹配这些类型的 `Value::Option` 时，改用 `Value::as_option()`。
- 共享前端现在会把函数实参、赋值、tuple/数组元素、struct 字段及 `Some`、`if`、`match` 中的预期类型传给 `None`，解释器与 VM 在这些上下文中保持一致的原生 `Option<T>` 表示。
- `Option<i8>` 及带具体类型的 `None` 现在使用动态原生布局，解释器和 VM 的局部声明、默认值与函数返回值保持相同存储语义。实验性 v8 字节码的 `None` 构造指令新增可选元素类型；旧 v8 文件需从源码重新编译，格式号仍为 v8。
- `Some(i32)`、`Some(usize)`、`Some(string)` 的运行时值改用动态组合的原生 `Option<T>` 布局。解释器、VM、模式匹配、迭代、标准库方法及集合键接受新值。Rust 宿主若直接匹配 `Value::Option`，需改用 `Value::as_option()` 或同时处理 `Value::Dynamic`；脚本代码无需修改。
- `string` 字面量、字符串运算和标准库结果现在使用原生包装对象；解释器、VM、集合键与 C API 均接受迁移后的值。Rust 宿主若匹配 `Value::String`，需改用 `Value::as_string()` 或读取原生负载；C ABI 字符串标签与字节码磁盘编码保持不变。
- `i8`、默认整数类型 `i32` 和 `usize` 的运行时值改为内联原生负载；字面量、运算、方法调用和字节码加载在解释器与 VM 中使用同一表示，集合长度、索引和计数也接受原生 `usize`。Rust 宿主若直接匹配 `Value::I8` / `Value::I32` / `Value::Usize`，需改用相应的 `Value::as_i8()` / `Value::as_i32()` / `Value::as_usize()` 或读取原生负载；C ABI 整数标签、Rils 源码及未冻结的 v8 字节码编码无需修改。
- `Range<T>` 的运行时 `type_of` 结果现在保留整数泛型参数，例如 `Range<i32>`；按旧字符串 `"Range"` 比较的脚本需改用完整类型名。原生值存储已抽离为 `rils_value` crate，Rust 宿主可独立使用其类型描述和负载容器。该 crate 的 API 已改为类型自行注册操作，原先的 `with_clone`、`with_equality`、`with_display`、`with_iterator` 等构造方法需改为 `register_method`；小型 Copy 负载直接内联存储。新增的 `DynamicLayout`、`DynamicValue` 和 `DynamicType` 支持运行时组合的泛型 `Option<T>` 布局；整数、`string` 和 `Option<T>` 布局工厂由标准库声明生成，`i8` / `i32` 已接入执行层。
- Exported Rust signatures now preserve `[T; N]` / `const N: usize` and formatting bounds. Removed `rils_any` / `rils_ref_any` type widening; unsupported exported types are compile errors. `Vec::from` requires an array. `std::io::write` / `write_line` require `Display` and invoke custom implementations in both backends; use `format!("{:?}", value)` for Debug-only values.
- The unfrozen v8 bytecode type encoding now includes symbolic array lengths and bounded generic parameters. Recompile previously generated v8 files; the format version remains 8.


- 移除 `#[rils_native]`：导出的固有方法与 trait impl 方法默认使用原生符号。未支持的签名需补充原生转换；字节码格式继续保持 v8。

- 带原生桥接的标准库方法不再自动登记数字 `BuiltinId`；`Vec::is_empty` 现在直接由 `len()` 的结果实现。`Vec` 已迁移方法与 `Range::next` 的旧编号已移除，调用使用原生符号。数组与 Vec 的迭代统一由 `IntoIterator` / `Iterator` 和共享执行入口驱动，不再使用旧 Sequence 成员分派。

- Trait 方法现可在声明处提供默认方法体；`Iterator` 的默认行为由 `rils_stdlib` 的 trait 方法体自动导出，解释器与字节码执行同一份定义。默认方法按关联类型 `Item` 生成签名，不再从接收类型的第一个泛型参数猜测元素类型；自定义迭代器只需实现 `next`，也可以按 trait 签名重写默认方法。默认方法和 `next` 的旧数字 `BuiltinId` 已移除。迁移：`take/skip/rev` 现在返回新的 `Iterator<Item>`，此前将结果标为原迭代器 `Self` 的代码需改用 `Iterator<Item>`。

- 标记 `#[rils_impl]` 的 Rust trait 方法现在从实际签名和关联类型推导 Rils 参数、返回类型及内建成员元数据；`Self::Item`、`Self::IntoIter` 和标准库 `Option` 等类型无需用 `#[rils_return]` 手动覆盖，trait impl 中使用该覆盖属性会报错。

- `Vec::into_iter` 和 `Range::next` 现在通过标准库原生符号调用，拥有型迭代器在 Rust 侧实现 `Iterator`。Rust trait impl 需在整个 impl 块上标记 `#[rils_impl]` 才能导出到 Rils，`Item` 和 `IntoIter` 等关联类型随实现导出；trait 方法不再允许单独标记 `#[export_rils]`。显式 Rils `IntoIterator` impl 现在需要同时声明 `Item` 和 `IntoIter`，`IntoIter` 必须实现 `Iterator`，且两者的 `Item` 类型一致。`Vec::from` 由固有方法导出。Rils 中实现 `Iterator` 的类型现在自动实现 `IntoIterator`，`into_iter` 返回自身；与它重叠的显式 impl 会报错。直接使用 `rils_stdlib` Rust API 的代码需注意：`Range::next` 现在返回 Rust `Option`，集合的 `IntoIterator::IntoIter` 现在是标准库的迭代器包装类型。

- 泛型 trait 可声明类型参数并在 impl 中指定类型实参；标准库导出 `FnOnce`、`FnMut`、`Fn` 三种泛型调用约束，解释器按精确签名与捕获行为检查。字节码编译器会明确拒绝当前无法验证的调用约束；Option/Result 的导出回调方法与 `core::ops` 的 `apply_twice`、`combine`、`chain` 自由函数现可在解释器和字节码中调用 Rils 函数及闭包，新增接收共享引用谓词的 `Option::filter`。Rust 导出实现可直接使用 `F: FnOnce(T) -> U` 等约束并返回普通值，回调错误由生成的隐藏实现传播。

- 零字段 struct 现可在括号内用 `(Marker {})` 构造；`Default` 派生的无字段实现也统一由 `rils_quote!` 生成。
- 整数和 `string` 的原生定义现在登记 `Default`、`Eq`、`Hash`，浮点数登记 `Default`；泛型 trait bound 与哈希键检查读取这些登记信息。浮点数仍不能作为哈希键。
- 非泛型 struct 和 enum 现可派生 `Eq`、`Hash`，用作 HashMap 键与 HashSet 元素；字段需是可递归哈希的基础类型或组合类型。`BitFlags` 保留给宿主 manifest 标记为 flags 的 enum。
- `#[derive(Clone)]` 现可用于 struct 和 enum，覆盖 unit、tuple 与 record 变体，并按字段调用其 trait 实现；`#[derive(Copy)]` 也支持非泛型 struct 和 enum，并检查所有字段均为 Copy。实现由 Rust 标准库 trait 模块注册的生成器展开。
- `Copy` 现在显式继承 `Clone`；实现 `Copy` 的类型也必须满足 `Clone`。

- Replaced the internal `SequenceIterator` type with `OwnedIterator`. Owned array and Vec iteration now moves each element when advanced; `into_iter()` and `for` retain their ownership behavior.
- Added borrowed `iter()` for arrays and `Vec<T>`. It yields `&T` through `Iter<&T>` without consuming the collection and works in both the interpreter and bytecode VM. Borrowed iterators cannot outlive their source, and structural Vec mutation during iteration is rejected.
- Added borrowed `iter()` for HashMap/BTreeMap and HashSet/BTreeSet, yielding `(&K, &V)` and `&T`. Ordered collections retain key order; mutation is rejected while iterator items still reference the source.

- Fixed bytecode compilation of `Clone::clone` method calls on types such as `string`; method resolution now selects the shared Clone builtin when no inherent method applies.

- Recursive structures now accept fixed-size heap-backed indirection such as `Box<T>`, `Vec<T>`, `HashMap<K, V>`, and `HashSet<T>`, instead of requiring `Box<T>` specifically. Inline recursive structs, tuples, arrays, and `Option<Node>` continue to produce an infinite-size diagnostic. Generic struct constructor arguments are retained in bytecode values so nested recursive fields validate and execute correctly.
- Added safe `Rc<T>` and non-owning `Weak<T>` handles with `Rc::new`, `clone`, `strong_count`, `downgrade`, and weak upgrade/count operations in both the interpreter and bytecode VM.
- Added `Cell<T>` interior mutability with `new`, `get`, `set`, and `replace` in both execution backends.
- Added runtime-checked `RefCell<T>` with `new`, shared and mutable borrows, and `replace` in both execution backends.
- Added `VecDeque<T>` with constant-time double-ended push/pop operations, endpoint reads, length checks, and clearing.
- Added `BinaryHeap<T>` max-priority queues for integers, characters, and strings, with owned push/pop, cloned peek, length checks, and clearing.
- Added `BTreeMap<K, V>` ordered maps with owned insertion, lookup, removal, ordered iteration, and cloned first/last key queries.
- Added `BTreeSet<T>` ordered sets with membership, set algebra, cloned endpoint queries, and owned ascending iteration.

### Breaking Changes

- Rust API 的 `Value::Range` 已由 `Value::Native` 负载取代，`RangeValue::new` 改为 `value::native_range`。直接匹配或构造旧变体的宿主代码需改用类型描述或范围构造函数；Rils 源码与实验性 `.rilbc` v8 格式无需修改。
- 实验性 `.rilbc` v8 的泛型参数 bound 改为结构化类型编码；已有 v8 文件需从源码重新编译。

- `.rilbc` v8 增加标准库原生符号导入表和 `CallNative` 指令，
  `string` 方法不再占用 `BuiltinId`。v8 loader 拒绝 v7 字节码；迁移期间 v8 尚未冻结，
  旧 v8 文件若引用已移除的 ID，也需从源码重新生成 `.rilbc`、
  Unity `.bytes` 及嵌入 `.rilslib` 的字节码模块。宿主 ABI 版本不变。
- Rust 代码应将 `BuiltinId::String*` 改为声明中的 `native_symbol` 和原生符号调用入口；
  字符串方法的稳定数字 ID 已删除；穷举匹配 `BuiltinMethod` 时需处理新增的 `Native` 分支。
- `Option::is_some/is_none`、`Result::is_ok/is_err/ok/err` 的数字 ID 已删除，
  Rust 调用方应改用声明的 `native_symbol`；引用这些 ID 的旧实验性 v8 字节码需重新编译。
- Rust 宿主若直接构造 `BuiltinDeclaration`，需填写新增的 `native_symbol` 字段；
  直接构造 `NativeFunction` 的代码需将 `function` 字段改为 `body: NativeFunctionBody::Rust(...)`。
- Rust 代码若自行构造 `BuiltinMember`，需为新字段 `native_symbol` 填写 `None` 或对应的规范原生路径；
  穷举匹配 `ResolvedCall` 时需处理新增的 `Native` 分支。

- Rust 标准库定义的符号路径现在按模块组织，例如 `core::option::option::is_some`、
  `core::iter::range::next` 和 `core::collections::binary_heap::push`。使用旧路径调用
  `builtin_id!` 或匹配 `BuiltinId::canonical_path()` 的宿主代码须改用新路径；
  原始数值 ID 保持不变。生成的 `.rils` 资源也从 `core/option.rils` 等平铺路径迁至
  `core/option/option.rils`、`core/collections/binary_heap.rils` 等模块目录；直接引用
  资源文件路径的工具须同步更新。Rils 的 `core::option::Some` 等公开入口仍由模块声明提供。
- `Rc`/`Weak` 的内部成员路径改为 `core::rc::rc::*` / `core::rc::weak::*`；其余成员的数字 ID 不变，
  `RcClone` ID 改由 `Clone` trait 实现替代。按旧路径匹配 `BuiltinId::canonical_path()` 或引用
  `BuiltinId::RcClone` 的 Rust 代码须更新，并重新编译引用旧路径的实验性 v8 字节码。
- `Cell` 的内部成员路径改为 `core::cell::cell::*`，数字 ID 不变；依赖旧内部路径的 Rust 代码
  须更新，并重新编译引用旧路径的实验性 v8 字节码。
- `Cell<T>::get()` 现在要求 `T: Copy`，不再克隆非 `Copy` 值；这类值可用 `replace()` 取回。
- 移除标准库名义类型 `Array<T>`；固定数组统一写作 `[T; N]`。已有的数组 `len`、`is_empty`、
  `contains`、`iter` 和 `into_iter` 操作仍可使用。
- 支持 `&[T]` 借用固定数组和 `Vec<T>` 的元素视图，避免传参时复制或移动整个容器；实验性 v8
  字节码增加切片类型标签，旧 v8 文件应重新编译。

- Rust 宿主若使用旧运行时类型，需将 `SequenceValue` 改为 `IndexedStorage`，将 `Value::BorrowedSequenceIter` / `BorrowedSequenceIterValue` 改为 `Value::BorrowedIndexedIterator` / `BorrowedIndexedIteratorValue`。此前的 `Value::SequenceIterator` / `SequenceIteratorValue` 已由 `Value::OwnedIterator` / `OwnedIteratorValue` 取代；Rils 源码中的 `Iterator<T>` 签名仍可使用。
- 移除旧 Sequence 的六个数字 ID（`0x0100` 至 `0x0105`），不再从 `core::sequence` 声明、解析或执行集合方法。引用这些 ID 的实验性 `.rilbc` v8 文件会在加载时被拒绝；从源码重新编译 `.rilbc`、Unity `.bytes` 及嵌入 `.rilslib` 的字节码模块。磁盘格式仍为未定型的 v8，不增加 v9。

- Rust consumers constructing `ExternalModuleExport` now supply `target_module`:
  `None` for value/type declarations, or the canonical target path for module
  exports. Module aliases preserve that target when their public name changes.

- Rust AST consumers constructing `Program` must initialize `language_declaration_spans`
  (empty for user code) and preserve it when merging parsed roots. Prefer
  `ParseCapabilities::USER` / `STANDARD_LIBRARY`; custom capability literals now also
  specify `declaration_only_bodies` independently of builtin attribute permissions.

- Type placeholder `_` in a type signature is now reserved for trusted
  language-package declarations. User code must provide a concrete type or use
  generic inference at the call site.

- 引用现在带有自动推导的词法作用域。`Option<&T>`、`Result<&T, E>`、`Vec<&T>`
  以及 tuple/array 和泛型实例可以在局部作用域中携带引用；来自函数参数的引用可以返回，
  局部值产生的引用仍禁止返回或存入全局值。直接引用字段的 struct/enum 约束保持不变。

- Lexer output no longer appends an `Eof` sentinel. `TokenStream` now owns a
  single grouped token-tree representation; parser and macro cursors determine
  end-of-input from cursor exhaustion. Consumers that previously removed or
  matched the trailing `TokenKind::Eof` should stop doing so.

- `rils_syntax::Stmt` 不再使用独立的 `Stmt::Public` 包装节点；可导出的 module、use、function、
  struct、enum、type alias 与 trait 声明现在直接携带 `Visibility` 字段。
- trait impl 现在执行孤儿规则：trait 或目标类型至少一方必须声明在当前项目中。此前对内建/Host
  trait 与内建/Host 类型双方均非本地的 impl 将被 frontend 拒绝。
- `rils.toml` 的项目源码根配置由 `script_paths` 更名为 `src`；`src` 接受单个字符串或字符串列表，默认值为 `"src"`。
- `.rilbc` 格式由 v6 提升为 v7：runtime member ID 与 intrinsic ID 合并为统一的 32 位稳定
  `BuiltinId`；runtime member 通过 `CallRuntime` 直接按 ID 分派，不再进入字符串 host import 表，
  数值 intrinsic 迁移到 `core::integer` 和 `core::float` 的保留号段。
- Host Manifest 二进制与 JSON 格式提升为 v5，新增完整 portable scalar 编码、enum 底层整数、枚举项和
  flags 元数据；Runtime、CLI 与 Analyzer 仍可读取 v1-v4，重新导出或链接时统一写为 v5。
- C ABI 提升为 version 7，新增 `RilsHostTypeV3`、宿主 enum 注册和拥有型 `RILS_VALUE_STRING` 句柄协议；
  native DLL、生成的 P/Invoke 与 `Rils.CSharp` facade 必须成套更新。
- C ABI 由 version 5 提升为 version 6，新增 `rils_runtime_set_output_callback`；native DLL、
  生成的 P/Invoke 与 `Rils.CSharp` facade 必须成套更新。
- `print!` / `println!` 改为 Rust 风格格式字符串语法；除空的 `println!()` 外，首参数必须是
  编译期字符串字面量。原来的 `println!(a, b)` 需要迁移为 `println!("{} {}", a, b)`。
- 根 `rils` crate 现在是纯 Rust 嵌入库，不再构建 `rils` binary。命令行工具迁移为 workspace 中不发布的
  `rils_cli` crate，仍生成名为 `rils` 的可执行文件；面向用户的说明和示例统一使用 `rils` 命令，
  仓库内部再由发布工具负责构建 CLI 产物。
- `rils` 不再在无参数时进入 REPL，而是显示帮助；请显式使用 `rils repl` 启动交互会话。
- `.rilbc` 格式由 v5 提升为 v6：编译器会为已静态确定类型的整数二元运算写入专用指令。v6 loader
  会明确拒绝 v5 及更早的产物。
- Host Manifest 二进制与 JSON 格式由 v2 提升为 v4：v3 新增无继承的字段化 inline value 类型，v4
  新增同名不同参数签名的宿主 overload set；
  `fields(...)` 可描述规范打包后不超过 16 字节的标量序列，旧 `f32x2/x3/x4` 输入保持可读。
  Runtime、CLI 和 Analyzer 仍可读取 v1/v2/v3，重新导出或链接时统一写为 v4。Rils 源码函数仍禁止重载。
- C ABI 由 version 4 提升为 version 5，新增 `RilsHostTypeV2`、
  `rils_runtime_register_host_types_v2` 和 `RILS_VALUE_INLINE_VALUE`。inline payload 固定 16 字节，
  以显式小端标量布局传输，不保证兼容宿主语言 struct 的内存布局。

### Migration

- 直接消费 AST 的 Rust 代码应移除对 `Stmt::Public` 的解包，改为匹配声明本身，并通过
  `Stmt::visibility()` 或声明的 `visibility` 字段判断是否为 `Visibility::Public`。
- 将违反孤儿规则的 impl 改为针对项目内 wrapper 类型实现外部 trait，或声明项目内 trait；不要直接
  为两个均来自内建、Host 或未来外部库的身份增加 impl。
- 将 `[project]` 下的 `script_paths = ["src"]` 改为 `src = "src"`；多个源码根改为 `src = ["path-a", "path-b"]`。
- 从源码重新生成全部 `.rilbc`、Unity `.bytes` 和嵌入 `.rilslib` 字节码模块；v7 loader 会明确拒绝
  v6 及更早产物。使用内建 ID 的 Rust 宿主代码应从 `RuntimeMemberId` / `IntrinsicId` 迁移到
  `BuiltinId`，将 `runtime_id!` 改为 `builtin_id!`，并将 `BuiltinMember::runtime_id` 改为
  `BuiltinMember::builtin_id`。
- 重新生成 Host Manifest v5，并将 native DLL、P/Invoke 和 `Rils.CSharp` facade 成套更新到 C ABI v7。
  字符串接收方必须通过 `rils_string_size/write` 复制内容并用 `rils_string_destroy` 消费句柄；宿主 enum
  应通过 v3 类型表声明枚举项，不再把逻辑 enum 暴露成普通整数类型。
- 将 Python 式多参数输出迁移为格式占位符；格式化参数现在只会被借用，打印后仍可继续使用非
  `Copy` 值。
- 升级到包含 v6 loader 的版本后，从源码重新生成所有 `.rilbc`、Unity `.bytes` 和嵌入
  `.rilslib` 的字节码模块。
- 重新导出 Host Manifest v4，并将 native DLL、生成的 P/Invoke 与 `Rils.CSharp` facade 成套更新至
  C ABI v5。使用值类型的宿主先通过 v2 类型注册接口声明 layout，再以逻辑类型名和
  `InlineValue` transport 注册函数；不要直接 `memcpy` 宿主 struct。

### Added

- VS Code completion now covers visible bindings, functions, types, traits, modules, enum variants, macros,
  keywords, and receiver fields in addition to methods. Completion is triggered for common Rils path and
  punctuation contexts, and the extension implementation has moved to a typed TypeScript structure.

- Analyzer 与 frontend 现在共用源码导出查询，支持函数、类型、trait 和模块的 `pub use` 多层
  重导出、别名、分组及通配导入。补全、Hover、定义跳转和引用查找保留原声明身份、签名与字段；
  不可解析或歧义的公开重导出在导入文件报告诊断，引用结果不重复列出同一位置。
- Analyzer 重建工作区时保留会话内 ProjectId；带项目身份的模块查询可区分不同项目中的同名模块。

- Standard library sources are now loaded as a trusted language package by the
  analyzer. Reserved `core`, `std`, and `prelude` module paths are accepted
  only for that package; workspace manifests cannot self-assign language
  package privileges. CLI and VS Code distributions include the same
  `rils_stdlib` package, and project-load failures no longer terminate LSP.
- VS Code 发布版优先使用 VSIX 内置的同版本 `rils-analyzer`，避免旧的 managed toolchain analyzer 与扩展协议不匹配。

- Analyzer edits are now resilient to temporary syntax errors: diagnostics are
  reported for the invalid revision while symbols, navigation, completion, and
  project exports continue to use the latest successfully parsed snapshot.

- Windows Release 新增自包含的交互式本地安装器：安装前显示版本、目标目录和 PATH 变更并请求确认，
  将 Rils toolchain 与全局 `rils-up` 安装到 `~/.rils`，自动更新用户 `PATH`，安装结束后保持终端可见；
  自动化环境可使用 `--yes`，或通过 `--no-path` 禁止修改 PATH。
- 发布流程现在可以生成包含 `rils`、`rils-analyzer`、示例和许可证的预编译平台环境包；GitHub
  Release 工作流会为 Windows、Linux 和 macOS 汇总归档及 SHA-256 校验文件，用户无需 Rust 工具链。
- 新增独立版本的原生 `rils-up` 管理器，初始版本为 0.1.0，不随 Rils toolchain 版本递增。不同 Rils
  版本安装到相互隔离的 toolchain 目录，全局唯一的管理器和固定代理根据环境变量、项目
  `.rils-version` 或全局默认配置选择 `rils` 与 `rils-analyzer`，并支持一次性的
  `rils +<version>` 调用。`rils-up self update` 从独立多平台 Release 校验并更新管理器，不改变任何
  已安装或当前选中的 Rils toolchain。
- Host Manifest、编译器、Analyzer、C ABI、C# facade 与 Unity 绑定生成器现已贯通 C# enum；Rils 侧
  获得可 `match`、可写固有 `impl` 的真实 enum，嵌套 enum 保留规范模块路径，`[Flags]` 自动实现
  `BitFlags` 并保留未命名组合的原始位模式。
- C dispatcher 与 `Rils.CSharp` 支持拥有型 UTF-8 string 参数和返回值；字符串句柄具有线程约束和
  明确的创建、复制、消费/销毁规则。
- Unity API 扫描与 handler 生成支持 `sbyte/short/byte/ushort/char/string`，并改进映射后同名成员的
  getter/setter 与非 `()` 返回值优先规则，避免稳定 API 被无信息量候选遮蔽。
- `Engine`、`BytecodeHost`、C ABI 与 `Rils.CSharp` 现在支持同步文本输出回调；回调保留
  `print!` 与 `println!` 的换行边界，未配置时继续输出到标准终端。
- 增加保留逻辑类型、portable host value 与 `Display`/`Debug` 格式说明的宿主值格式化回调；
  C#/Unity 可在文本输出前还原 inline value 或 handle 并使用对应托管对象的格式化结果。
- C ABI 与 `Rils.CSharp` 增加一次允许全部 Rils 标准库宿主能力的入口，能力集合直接从
  `rils_builtins` 声明派生；Host Registry 冻结后仍会保留标准库实现和输出回调。
- 增加共享的格式字符串解析与检查，支持 `Display` 的 `{}`、`Debug` 的 `{:?}` / `{:#?}`、
  整数进制、浮点科学计数法、宽度、对齐、填充、符号、零填充、精度和花括号转义；解释器与
  字节码标准输出使用同一实现。
- 增加内建 `core::fmt::{Display, Debug, Formatter, FormatError}` 声明和
  `#[derive(Debug)]`；Struct 与 enum 派生会补充泛型 `Debug` 约束并支持漂亮输出。
- `rils run <directory>` 现在接受包含 `rils.toml` 的可执行项目目录，自动定位 `src` 中的
  `main.rils` 并按项目配置加载模块和宿主 Manifest。
- Host Contract、C ABI 与 `Rils.CSharp` 支持固定布局 inline host value；C# 提供
  `RilsInlineValue`、字段化 `RilsHostValueLayout`、无分配 reader/writer、`NamedValue` 及显式规范打包接口。
- Host Manifest 支持同名不同参数签名的宿主函数重载；编译器按精确参数类型和 Host 继承距离静态
  选择唯一候选，字节码与运行时按名称和签名链接，Analyzer signature help 展示全部候选。
- `rils.toml` 支持通过 `[unity.bindings].assemblies` 声明 Unity 绑定程序集；Unity Editor 扫描器会按
  namespace/type 元数据分类并保留可表达的 overload，仅将映射后参数签名碰撞写入冲突报告。
- Unity 绑定生成器从同一 Binding IR 输出 `.rils/manifest/unity/*.rilhm` 与项目级
  `Assets/RilsGenerated/Bindings/*.g.cs` direct handler；提供仓库根 Python 入口及 `--check`，
  Player 通过静态注册桥使用生成代码，无需运行时反射。

### Fixed

- Analyzer refreshes the edited document's semantic spans and new symbol definitions
  without rebuilding the entire workspace; invalid edits no longer reuse old spans
  for semantic highlighting.

- Analyzer 不再因单个 Host Manifest 读取、解码、ABI 校验或合并失败退出：启动加载其余有效片段，
  热重载失败保留上一次有效宿主模型，合并失败不泄漏部分声明。源码读取失败会报告路径。
- 错误的 LSP 通知参数不再终止服务；请求参数错误返回独立错误响应。关闭过程容忍在途消息，
  并在等待 IO 线程前释放通道，避免退出挂起。VS Code Manifest 扫描失败不再阻断客户端启动。

- Analyzer workspace discovery now keeps loading nested `rils.toml` projects
  when a repository-level legacy scan encounters an unrelated invalid script
  path. Cross-module navigation in projects such as `task_board` and
  `telemetry_pipeline` remains available.
- Trusted standard-library declaration bodies are marked `compiler_internal`;
  their signature-only placeholders no longer produce user-facing Problems
  diagnostics, while symbols and definitions remain indexed.
- Standard-library syntax errors, unknown signature types and duplicate declarations
  remain visible in LSP diagnostics. Trusted builtin replacements no longer grant
  the same exception to user declarations or host symbols. Workspace directory
  scan failures are reported without discarding other discovered projects.

- frontend 现在使用项目内 trait/type 的稳定 `DefId` 检测重复 trait impl；跨模块导入同一声明时
  解释器与编译器都会在执行前拒绝，不同模块中的同名声明不会误碰撞。
- 带 trait bound 的条件 trait impl 现在由共享 frontend 明确拒绝，并保留泛型参数源码范围；配置
  项目的解释器与字节码编译器不再出现一个运行时报错、另一个忽略约束的行为分歧。
- trait impl 的 associated type 契约现在由共享 frontend 检查，覆盖缺失成员、额外成员和泛型参数
  数量不一致；配置项目的解释器与字节码编译器会在执行前返回一致诊断。
- 配置项目的 AST 解释器现在按顶层 `use` 依赖初始化模块，不再要求被依赖模块的路径按字典序排在
  使用方之前；模块导入循环会返回明确错误。
- 解释器和字节码 VM 的 struct/enum pattern 现在保留声明模块的名义类型身份；不同模块中同名、
  同 variant 的 enum 不再互相误匹配。
- Analyzer 现在正确识别 Host enum 与 variant：Hover 显示底层整数类型、原始值及 `BitFlags` 信息，
  并按当前 token 区分 `Enum` 与 `Enum::Variant`；Host 类型保留 Manifest 模块路径，项目符号统一以
  `crate` 为 Hover 根路径。注入的 Host enum 虚拟声明不再污染文件开头或其他模块的语义着色，表达式
  与 pattern 中的枚举项现在使用一致的 variant 分类。补全同时包含枚举项元数据和 Rils 侧为 Host
  类型声明的固有 `impl` 方法。
- 项目级文件编译现在会为入口之外的模块注册标准原生宏；多文件项目中的 `assert!`、`print!` 和
  `println!` 不再被误报为未知宏。
- 共享同一返回类型的 Host overload 现在会把该返回类型继续传递给未标注的局部变量，链式 receiver
  调用不再因为前端把 overload set 压缩为未知返回类型而要求显式类型标注。
- Analyzer Hover 现在按解析后的完整 Host 函数路径归组 overload；不同模块中的同名函数不再被误当成
  同一组候选展示。
- Analyzer Hover 现在以高亮的项目/模块或所属类型路径作为标题，并显示精简的声明主体；字段显示
  `name: Type`，枚举 record variant 字段会保留完整的 `Enum::Variant` 上下文。内建类型保持紧凑，
  不显示项目路径。
- Host 类型通过 glob 导入后，其关联 Host 函数路径也会解析到规范类型路径；例如
  `use unity_engine::*; Vector3::new(...)` 不再需要写完整模块名。

### Changed

- VM 对静态类型已知的整数二元运算使用类型专用分派，减少热循环中的数值类型匹配；动态或非整数
  运算继续使用通用指令路径。

## 0.3.0 - 2026-08-22

### Breaking Changes

- Host Manifest 二进制与 JSON 格式提升为 v2，新增命名宿主类型、单继承和逻辑类型到 ABI transport
  的映射。Runtime、CLI 和 Analyzer 仍可读取 v1，重新导出或链接时会写为 v2。
- C ABI 从 version 2 提升为 version 4。version 3 引入 trait implementation 枚举和 opaque script
  value 生命周期接口；version 4 新增 `rils_runtime_register_host_types` 和
  `rils_runtime_register_host_functions_v2`。使用命名宿主类型的调用方必须先注册类型，再以逻辑类型
  与 transport 分离的参数结构注册函数；`rils_script_value_call_trait` 同步增加逐参数 transport/逻辑
  类型描述数组。仅使用 primitive/`HostHandle` 的宿主函数旧注册入口继续兼容。
- `.rilbc` 格式由 v4 提升为 v5，新增经过 verifier 校验的 trait implementation 表；已有 `.rilbc`、
  Unity `.bytes` 和 `.rilslib` 内嵌模块需要从源码重新编译。

### Migration

- 从 0.2.x 升级后，使用源码重新生成所有 `.rilbc`、Unity `.bytes` 和内嵌字节码的 `.rilslib`；v5
  loader 会明确拒绝旧格式文件。
- 重新导出或链接 Host Manifest，使其写为 v2。v1 Manifest 仍可被 Runtime、CLI 和 Analyzer 读取，
  但不再应作为新发布产物。
- C/C# 宿主必须将 native DLL、`rils.h` 生成的绑定和 `Rils.CSharp` facade 成套更新至 C ABI v4。
  使用命名宿主类型时，先注册类型表，再通过 v2 函数注册接口提供逻辑类型与 transport 描述；持久
  script value 的 trait 调用也要传入逐参数描述数组。

### Added

- 增加解释器与字节码 VM 共享的 `ExecutionLimits`，默认将脚本调用限制为 1024 层。AST 解释器会
  按需增长栈段，字节码 VM 继续使用显式帧；两者超限时均返回可诊断错误，不再依赖宿主线程栈崩溃。
- Host Contract、编译器、Runtime、Analyzer 和 C# facade 现已贯通命名宿主对象类型与单继承；派生
  类型可传给基类参数并调用继承的 receiver 方法，当前在 C ABI 上统一使用 `HostHandle` transport。
- C# trait 调用可为参数携带逻辑宿主类型；RilsForUnity 生命周期回调现以
  `unity_engine::GameObject` 暴露宿主对象，而不是丢失类型信息的裸 `HostHandle`。
- `Rils.CSharp` 增加与 handler 分离的宿主模块/函数 descriptor、确定性稳定 ID 和单模块
  `.rilhm` builder；Unity 集成可由同一份 Binding IR 生成编译期契约并注册 Player 静态绑定。
- 增加内建 `Default` trait 和 `#[derive(Default)]`。基础标量、tuple、数组、`Option` 与空集合具有统一默认值；Struct 派生会检查每个字段的 `Default` 约束，并由解释器、字节码编译器和 Analyzer 共享同一展开结果。
- Trait 支持声明 supertrait；解释器、编译器和 Analyzer 会统一要求 impl target 满足全部 supertrait。RilsForUnity 的 `RilsBehaviour` 现在继承 `Default`，新建模板会自动添加 `#[derive(Default)]`。
- impl 内的 `Self` 现在统一解析为当前具体类型，支持在解释器和字节码中使用 `Self { ... }` 与
  `Self::associated(...)`；Analyzer 会显示具体类型声明，并为类型及关联方法提供定义跳转。
- 字节码、C API 与 C# facade 支持发现具体 trait 实现、通过 `Default` 构造持久 opaque script value，
  并以 trait 方法身份连续调用；RilsForUnity 生命周期不再依赖源码正则或同名模块函数。

- 增加实验性 `.rilslib` 库容器、`rils library compile/verify` 命令和严格加载校验；库项目自身的
  `[lib].prelude` 现在会参与独立库编译。当前阶段先支持显式导出与验证，二进制依赖链接仍在后续实现。
- RilsForUnity 在 Editor 启动时自动校验内置 Host Manifest；缺失、损坏或与当前绑定不一致时会
  原子重建并重新导入 `.rils` 资产，不再要求用户先执行生成菜单。
- `compile_file` 允许把库自身 `[lib].prelude` 作为资产入口编译，保证只注入一次并同时加载库项目；
  RilsForUnity 同步增加空脚本和完整 `RilsBehaviour` 模板的右键创建菜单。
- Struct 现在支持 `struct Name;` 单位声明和 `struct Name {}` 零字段声明；RilsForUnity 的
  `RilsBehaviour` 创建模板使用 prelude 自动导入的 trait，不再生成显式 `use`，并会把重名或含空格的
  文件名规范化为合法 Rils 模块标识符。

- `use` 增加公开成员通配导入和递归分组导入，支持 `use path::*;`、别名、嵌套
  `use path::{item, child::{nested, other}};`。
- Analyzer 增加项目级跨文件公开导出索引，编辑器可以在工作区范围内解析和跳转符号。
- Unity 运行时 facade 和导出流程迁移到独立的 `RilsForUnity` 项目，Rils 主仓库保持宿主无关。
- Host interop 增加 session-bound `HostHandle`、C# 宿主注册桥接，以及 Unity 生命周期测试支持。
- Host Manifest 支持 `.rils/manifest/**/*.rilhm` 多 fragment 自动发现和兼容片段合并；冲突声明
  仍然报告错误。

### Fixed

- Analyzer Hover 现在会标注类型的定义模块，以及 field/enum variant 所属的类型；struct 和 enum
  声明最多展示前 8 个成员，并明确提示剩余数量，避免大型类型产生过长的 Hover。
- Analyzer 的项目索引现在会跨模块保留公开函数的完整签名与展示声明；通过显式、分组或通配
  `use` 导入的函数可参与调用结果推导，Hover 不再显示未知类型，未标注的局部变量也会恢复
  `: Type` inlay hint。编辑导出文件时会先分析最新文本再刷新项目索引，避免类型信息短暂丢失。
- Struct 字段声明、成员访问与 `Type { field: value }` 实例化字段现在会显示 `field name: Type`；
  Analyzer 会根据 receiver 或构造类型关联字段定义，支持同文件及跨模块定义跳转，并为 impl 内的
  `self`、`&self` 与 `&mut self` 引用保留实际 receiver 类型。Windows 上来自 VS Code 的等价文件
  URI 会先统一到项目索引使用的形式，避免同一打开文件被重复分析后丢失字段类型和跳转信息；
  对引用 receiver 的字段借用也会保留完整类型，例如推导为 `&mut Vec<Task>` 而非 `&mut _`。
- Analyzer 现在会从数组、集合、Range 以及自定义 `Iterator` / `IntoIterator` 的关联类型推导
  `for item in iterable` 的循环绑定类型，并显示 `item: Type` inlay hint。内建方法的嵌套泛型返回
  类型会保留具体实参，因此 `values.into_iter()` 可显示完整签名并继续推导循环项类型；VS Code
  也会按普通类型相同的 scope 高亮 `Vec`、`HashMap` 等内置类型，并在源码及 Hover 代码块中
  用独立的 enum member scope 高亮 enum variant；方法 receiver `self` 在声明和方法体中统一按关键字高亮。
- Analyzer 现在会在补全列表和 Hover 中显示用户函数、泛型类型、trait、固有方法及 enum variant 的完整
  声明；泛型 receiver 的方法返回值会按实际类型实参推导。跨文件 `use` 导入保留真实符号类别，
  record/unit/tuple enum variant 在构造与 match 模式中均可正确识别并跳转。
- 宿主类型现在会在 frontend 名称解析阶段统一规范化完整身份；`use module::*`、显式类型导入和
  `as` 别名可用于函数参数、字段及嵌套类型，编译器与 Analyzer 不再因短名丢失继承 receiver 方法。
  未导入的宿主短名和多个通配导入产生的同名类型会在 lowering 前给出明确诊断。
- Trait implementation 元数据现在保留声明 `SourceId`；RilsForUnity 导入项目级 module 时仅为当前
  `.rils` 源文件创建 entry 子资产，不再把其他脚本的 `RilsBehaviour` 实现重复挂到每个主资产下。

## 0.2.0 - 2026-08-16

### Breaking Changes

- `.rilbc` 格式由 v1 提升为 v4：除显式整数转换和稳定 ID 的 intrinsic 调用指令外，v4
  增加来源文件表，并让所有持久化 Span 携带 `SourceId`。已有 `.rilbc`/Unity `.bytes` 需要从
  源码重新生成。

- 移除原有的 `int` 和 `float` 类型名。整数与浮点数现在使用明确的 Rust 风格类型：
  `i8`、`i16`、`i32`、`i64`、`i128`、`isize`、`u8`、`u16`、`u32`、`u64`、`u128`、
  `usize`、`f32` 和 `f64`。
- 无约束整数与浮点字面量分别默认推断为 `i32` 和 `f64`。数组、Vec、tuple 字段和集合长度相关
  的索引统一使用 `usize`。
- Rust 宿主侧原有的通用整数/浮点 Value 表达已替换为具体数值 variant；依赖旧 `Value::Integer`
  或 `Value::Float` 的宿主代码需要迁移到对应的具体类型。

### Migration

- 将脚本中的 `int` 替换为实际需要的整数类型；一般业务整数使用 `i32`，索引和集合长度使用
  `usize`。
- 将脚本中的 `float` 替换为 `f32` 或 `f64`；未显式约束的小数字面量仍默认使用 `f64`。
- 更新宿主函数签名、Analyzer 断言和序列化代码，使其保留具体数值类型，不再执行隐式整数/浮点
  扩宽。
- Unity 发布流程应在 Editor 或构建阶段生成 `.rilbc`/`.bytes`，Player 通过
  `RilsRuntime.LoadBytecode(byte[])` 加载。`.rilbc` v4 包含 `usize/isize` 时与目标指针宽度相关，
  32 位和 64 位产物不能混用。

### Added

- SourceId 已贯通 lexer/parser、静态分析、HIR/MIR、字节码格式与 verifier、解释器、Analyzer、
  CLI 和 C API。项目及兼容模块加载会为每个脚本分配确定的来源标识，跨文件编译和运行错误可报告
  实际依赖文件；Analyzer 的符号 ID、定义与引用也保留文件身份。
- 增加 `HashMap<K, V>` 与 `HashSet<T>` 的拥有型运行时实现、共享内建声明和字节码 core imports。
  首版支持标量 `Eq + Hash` 键、CRUD、Map 的拥有型查询/键值迭代、Set 集合代数以及消费式 `for`；
  Analyzer 同步补全 `std::collections`、构造函数和实例方法。
- string 增加 `len/is_empty/contains/starts_with/ends_with/find/trim/replace`；数组和 Vec 增加
  `is_empty`，Vec 增加 `clear/truncate`。这些方法共享内建声明，并已贯通解释器与字节码 VM。
- string 增加 Unicode 大小写、首尾裁剪、重复、反向查找、前后缀剥离，以及
  `chars/bytes/lines/split` 拥有型迭代；内建迭代器增加 `count/last/nth/collect_vec/take/skip/rev`，
  可链式使用并直接进入 `for`。Analyzer 补全和解释器/字节码 VM 使用同一声明。
- `Iterator` 增加通用默认方法 `map/filter/filter_map/fold/for_each/any/all/find/position/enumerate`；
  现有消费与适配方法也可由自定义 `Iterator` 实现复用。谓词查询支持短路，`filter/find` 通过
  `&Item` 检查非 Copy 元素。Analyzer 同步提供内建和自定义迭代器的方法补全。
- 数组和 Vec 增加不移动查询值的 `contains(&T)`；Vec 增加拥有型 `insert/remove/swap_remove/extend`，
  并在元素仍被引用时拒绝会使索引失效的重排操作。
- Option 增加 `expect/take`，Result 增加 `expect/ok/err`，以便在不手写 match 的情况下提供上下文错误、
  取出可选值或在 Result 与 Option 之间转换。
- Option 增加 `or/xor/replace`，覆盖备用值选择、互斥存在判断和原地替换；编译器 lowering 现在保留
  receiver 的静态类型，用于可靠区分不同内建类型上的同名方法。
- Result 增加 `unwrap_err/expect_err`，使错误侧提取与现有成功侧 `unwrap/expect` 保持对称。
- Option 增加惰性的 `map/and_then/or_else`，Result 增加 `map/map_err/and_then/or_else`；回调签名支持
  方法级泛型推断，解释器与字节码 VM 行为一致，Analyzer 可直接从共享内建目录提供补全和签名。
- 增加共享 `rils_builtins` crate，通过声明宏和递归类型表达式集中描述内建 module、primitive、
  struct、enum、trait、function、成员、稳定 intrinsic ID、实现后端和文档。首批整数 intrinsic、
  标准模块签名和 Analyzer 符号开始复用编译期静态表，不依赖外部标准库文件。
- 增加 `Target::try_from(integer)`、`to_f32/to_f64`，以及整数的 `checked_*`、`wrapping_*`、
  `saturating_*` 和 `overflowing_*` 加减乘方法；checked 除法和余数也已提供。
- 整数增加位计数、前导/尾随零、旋转、`pow`、`div_euclid/rem_euclid` 和 `abs`；同时补齐
  neg/abs/pow 的 checked、wrapping、saturating、overflowing 模式，并覆盖 signed MIN、除零和
  幂溢出边界。
- 整数增加 `MIN/MAX/BITS` 关联常量、`swap_bytes/reverse_bits`，以及 shift 的 checked、wrapping、
  overflowing 模式；共享声明同步驱动类型推断、解释器、字节码 VM 和 Analyzer 补全。
- f32/f64 增加分类与符号判断、取整、`abs/signum/copysign`、`sqrt/recip`、`min/max/clamp` 和
  `mul_add`，并提供 `MIN/MAX/EPSILON/MIN_POSITIVE/NAN/INFINITY/NEG_INFINITY` 关联常量；解释器、
  字节码 VM、类型检查和 Analyzer 复用同一浮点 intrinsic 目录。
- 增加 Rust 风格整数 `as` 表达式以及 `1_i32` 形式的分隔后缀。静态检查只接受不会缩小类型范围
  的转换；`i32 as usize` 对负值运行时报错，`usize as i32` 等潜在有损转换直接拒绝。解释器、
  HIR/MIR、字节码 VM 和 Analyzer 使用同一规则。

- 增加共享 `rils_project` 项目模型和 `rils.toml`：支持项目名、多个 `src` 源码根以及可选
  `[host].manifest`，并按脚本相对路径自动建立模块目录。项目入口必须提供零参数 `fn main()`；
  项目模式不再使用外部 `mod name;`，无项目文件时保留旧加载行为。
- 增加 `crate::`、`self::`、`super::` 路径锚点，并同步解释器、静态分析、字节码符号解析和 VS Code
  高亮。Analyzer 可按项目目录及 `use` 别名补全子模块和目标文件的公开声明。
- Host Manifest 支持 `.rils/manifests/**/*.rilhm` 多 fragment 自动发现，以及 `rils.toml` 的
  `manifests` / `manifest_dirs`。Analyzer、源码编译与 CLI 复用确定性严格合并规则；新增
  `rils host-manifest link` 将开发期 fragments 链接为 Player 使用的单一 `.rilhm`。

- 增加编译期 `HostContract`、`compile_with_host`/`compile_file_with_host` 和
  `BytecodeModule::validate_host`。自定义宿主函数现在参与名称解析、类型检查、数值字面量约束和
  bytecode import 生成，不再局限于硬编码标准库导入。
- 增加严格、版本化的 Host Manifest v1 `.rilhm` 二进制格式，包括独立格式头、去重字符串表、固定
  函数记录、紧凑类型表、资源上限和覆盖规范 payload 的 FNV-1a-128 契约哈希。JSON 保留为显式
  Editor/工具交换格式，并可通过 `rils host-manifest compile/export-json` 转换。
- 增加 C ABI 的批量宿主函数注册、独立 capability 授权、统一 dispatcher、注册表冻结和显式
  module 宿主校验，以及二进制 Manifest 注册/导出。第一阶段反向调用支持 `()`、`bool`、
  `i32/u32/i64/u64` 和 `f32/f64`，并拒绝 dispatcher 重入 C API。
- 增加全部定宽整数、`isize`/`usize`、`f32`/`f64` 和 `char`，并支持根据标注、参数、返回值、
  运算及索引用法约束无后缀字面量。
- 增加实验性 `.rilbc` 显式磁盘格式，当前为 v4，包含独立的格式版本、语言版本、宿主 ABI、目标指针宽度、
  来源文件表、section 目录、CRC32、严格资源上限和加载后 verifier。
- 增加 `BytecodeModule::to_bytes/from_bytes/write_file/read_file`，以及 CLI 的 `compile`、`verify` 和
  `run` 子命令。
- 增加 `compile_file` 的递归外部模块编译，以及按名称调用公开字节码函数的宿主入口。
- 增加宿主无关的 `rils_capi` Windows x86_64 动态库、线程绑定 generation 句柄、panic 边界、
  标量值协议、源码编译、字节码加载、字节码内存/文件导出和实例调用接口。
- 增加 `.NET Standard 2.1` 的 `Rils.CSharp` facade，包括 `Compile/CompileFile`、
  `GetBytecode/WriteBytecodeFile`、`LoadBytecode/LoadBytecodeFile` 和标量转换。
- 增加 Python C# 绑定生成器、Windows C API 构建脚本，以及 Unity drop-in 包导出脚本。Unity 包将
  C# 源码放在 `Rils.CSharp/`，原生库放在 `Internal/x86_64/`。
- 增加 C API/C# 真实 DLL 冒烟测试、损坏字节码拒绝测试和编译—导出—加载往返测试。
- Analyzer 和 VS Code 插件可加载经过 verifier 的 `.rilhm`，宿主函数参与诊断、类型推断、hover 与
  语义符号；在模块路径的 `::` 后提供子模块/函数补全，并展示签名和 capability，支持模块 `use` 别名。

### Fixed

- 修复宏表达式片段对未闭合 `[]` 前缀执行解析时可能栈溢出的问题；`assert!(values[index] == text)`
  现在会稳定展开，并由所有权检查报告非 Copy 索引移出错误。

### Changed

- 重组 `examples/`：相关的基础语法合并为可验证单文件场景，并新增任务看板与遥测流水线两个标准
  多模块 Rils 项目；确定性示例现在同时校验解释器、字节码 VM 和固定返回值。
- Analyzer 为每个工作区文件分配稳定 `SourceId`，并以 `SymbolId` 关联定义和引用；定义跳转与查找引用
  不再通过名称猜测，能够区分局部遮蔽、不同文件的同名声明，并追踪项目模块中的公开函数引用。
- Analyzer 的 `.` 补全现在基于 receiver 表达式推断类型，并直接枚举共享内建目录中的 string、数组、
  Vec、Option、Result 等成员；LSP 同时声明 `.` 为补全触发字符，并能在成员名尚未输入完整时恢复分析。
- Analyzer 增加 signature help：输入 `(` 或 `,` 时可显示用户函数、Host Manifest 函数和内建方法的
  参数签名与当前参数位置，并能处理尚未闭合的调用、嵌套调用及集合字面量中的逗号。
- Parser 现在会在宏片段匹配前报告未闭合或错配的 `()`、`[]`、`{}`，避免编辑未完成调用时出现
  递归栈溢出。
- 内建目录现在统一描述现有 Option、Result、数组、Vec、Range、Iterator 与 Clone 成员的签名、receiver
  所有权和稳定运行时 ID；frontend 的成员类型、所有权分析、内建 arity、Analyzer 全局符号与解释器
  分派开始直接读取同一目录。编译器和 VM 的 core import 签名也由该目录生成，Option/Result 的
  `is_some/is_none/is_ok/is_err/unwrap/unwrap_or` 方法现已与解释器保持一致。
- `Vec::len()` 和相关集合长度接口返回 `usize`。
- 解释器、静态分析、HIR、MIR、字节码 VM、Analyzer、VS Code 语法高亮、示例和语言文档同步使用
  具体数值类型。
- C# 绑定代码统一命名为 `Rils.CSharp`；`rils_capi` 保持宿主无关，Unity 特化留在托管层与项目侧。

## 0.1.0

### Added

- 初始 Rils 语言、树遍历解释器、静态分析、HIR/MIR/字节码 VM 和 Analyzer。
- Rust 风格的显式所有权、词法局部引用、函数与闭包、struct/enum、trait/impl、泛型、模式匹配、
  模块、宏、数组、Vec、Option、Result 和迭代器基础能力。
- VS Code 语法高亮与语言服务器支持，以及用于验证解释器和字节码一致性的示例与测试。
