# Rils TODO

本文档记录尚未完成的优化、新特性和生态工作。条目按主题归类，不绑定具体版本；实际排期
会根据使用场景、兼容性和测试结果调整。已完成的能力应从这里移除，并同步到正式文档。

当前 0.5 已完成底层无 `Value` 字节码 VM（线性 `VmStack`、`LayoutTable` 与函数级 `DropFlags`）、
`LinkedBytecode` / `VmInstance` 实例复用、静态化原生标准库调用 ABI 与强类型 Rust 宿主绑定接口
（`TypedFn` / `BytecodeHost::register_typed` / `register_raw_host_function`），相关说明见
[字节码文档](docs/bytecode.md)与[Rust 嵌入文档](docs/rust-embedding.md)。

## 0.5 后续与生态收尾

### 宿主绑定、宏与基准门禁

- **用户结构体强类型派生宏**：为自定义 Rust 结构体提供可选派生（规划置于 `rils_host_macros`），
  自动生成 `RilsType` / `IntoRilsSlot` / `FromRilsSlot` 编解码实现，保持主 crate 无额外过程宏耦合。
- **0.5 基准矩阵与 CI 门禁**：`tools/rils-bench`（含 `0.5-core` 套件中的强类型宿主调用与标量/容器/迭代/编译场景）
  和 `tools/benchmark-analyzer.py --include-large` 已就位。后续待 C ABI 独立仓库（`rils-lang/rils-capi`）
  适配 0.5 `RawHostFn` / `VmInstance` 后补齐 C ABI 吞吐基准，并在性能目标冻结后评估宽松 CI 回归阈值。

### 外部工具与宿主绑定仓库演进

- `rils-up` 已拆出至独立仓库 [rils-lang/rils-up](https://github.com/rils-lang/rils-up)，`rils-capi` 与
  `Rils.CSharp` 已拆出至独立仓库 [rils-lang/rils-capi](https://github.com/rils-lang/rils-capi)。后续在 0.5
  核心 crate 发布后同步升级 `rils-capi` / `RilsForUnity` 接入 0.5 强类型与 raw ABI，并按需补齐 `--strip`
  裁剪字节码导出接口。

## 文件声明与静态存储

- 为标准库设计可显式声明的编译期运算协议，使常量初始化将来可以调用经过验证的运算符或函数。
- 评估在 `match` 中按元素匹配元组和固定数组常量，覆盖嵌套值、借用的待匹配值与穷尽性检查。

## 原生存储的后续优化

连续元素存储、声明选择后端、外置初始化状态和拥有型游标已实现，当前协议见
[值层文档](crates/rils_value/README.md)与[标准库文档](crates/rils_stdlib/README.md)。

- 连续后端已缩小固定头、按需建立迭代计数，并复用元素描述；普通叶子布局比较、
  单字段移动和完整元素区的消费检查已消除逐元素临时分配。短期读写视图已内联常见路径，
  深路径保留按需分配；继续优化组合类型的跨域比较及 Rust 边界转换，仍不引入逐元素常驻包装。
- 已有空容器、短序列及数组/序列的浅层与深层读写基准；数组元素和组合字段访问仍会创建
  临时布局句柄，继续优化布局域元数据，并补充多层递归树的规模基准。
  使用 `python tools/benchmark.py` 的 `sequence-*` 与 `storage-projection-*` 场景区分常驻内存、预留容量与临时分配，
  不将单一场景收益推广到所有结构。尚未设立性能发布门槛。
- 有序 Map/Set 和 Deque 目前仍使用连续序列。若改用树结构或环形缓冲区，先讨论后端协议，再由标准库声明选择。
- 用交替泛型实例及深层字段基准评估直接字节偏移和元数据占用，
  覆盖部分 move、字段恢复和父子引用租约。
- 用 `vm-variant-bind` 单独评估成功绑定嵌套字段时构造引用路径和取得租约的成本，覆盖通过绑定写回及父值替换检查。

## 泛型 trait bound 一致性

- 泛型自由函数与 impl 方法已共用具体实例缓存，普通 trait 约束与条件 impl 已接入共享查询；Fn/FnMut/FnOnce 的参数签名、捕获能力与重复消费已接入共享前端和字节码。继续支持类型声明与 impl 级别的 callable bound，以及捕获局部环境的泛型函数实例化。
- 标准库结构体固有方法的类型参数约束已从 Rust impl、方法和显式存储映射导出，`Cell<T>::get()` 的 Copy 条件已接入共享静态检查。后续把其他声明形式的约束投影收拢到相同协议，并扩展复合类型谓词；Rils 源码 `where` 语法仍待设计。
- 关联函数的 owner 参数与方法参数需要独立表达，当前不支持 `Owner::<T>::method::<U>` 两组显式参数。
- 数组签名已支持 `const N: usize` 与长度推导；后续扩展 const 表达式、函数体内的 const 值读取与显式 const 实参。

## 优化项

### 字节码执行性能

- 用 `vm-string-split` 继续定位显式 `next()` 的剩余开销。同样分割 1 万次并求长度，
  这条路径比 `for` 多约 81 万次分配。只检查 `Some(_)` 时，约 40% 的采样栈经过
  `cursor::call_registered`，约 11% 经过 `builtin_owner_name`。优先评估在链接时绑定所属声明，
  让调用按实际 receiver 验证声明身份，并用 `Some(part)` 求长度对照模式绑定成本。
- HashMap 计数时，约 25% 的采样栈经过 `digest` 为 `DefaultHasher` 解析布局的路径。
  评估按声明身份复用具名原生布局，覆盖独立宿主声明和用户自定义 Hash 的分派。
- 以相同循环体的直接调用与内联对照，跟踪跨脚本调用帧传递标量的分配。
- 数值编解码已移除临时布局构造，数值运算已直接绑定声明生成的原生结果构造器；
  用百万轮 `vm-modular-loop` 与 `vm-counter-loop` 跟踪预热后的耗时和分配量。
  十二种整数已支持与拥有值、引用共用调用帧。用循环内的记录字段、枚举匹配和集合索引定位投影开销，
  评估让经过布局和存活检查的 Copy 叶子直接进入紧凑槽，覆盖嵌套投影、部分移动和借用来源。
  用 `vm-family-loop` / `vm-mixed-family-loop` 作为独立整数运算对照。浮点数继续走通用运算路径，
  按浮点负载的实测结果评估是否需要类型化运算。新增存储协议先讨论。
- 降低简单字节码程序的冷启动成本：按需准备标准库类型及关联类型声明，区分首次初始化、
  字节码解码校验、链接与执行时间；保留完整 verifier 检查，并覆盖多次加载与宿主声明隔离。

### 标准库实现继续收拢

- 基础入口、枚举变体导入及 Option/Result 已有方法的转换桥已由声明驱动；标准库 trait
  默认方法的安装和分派已共用声明及 trait 身份；Iter 及集合 IntoIter 的创建、推进和输出
  已使用显式 cursor 存储声明。Iterator 到 IntoIterator 的通用实现由标准库完整 impl
  声明导出，约束、关联类型和方法体使用共享查询。数组/切片成员已通过显式结构映射声明。每项限定独立 feature 范围，
  不将后续优化作为已完成分支的收尾条件。
- 优化通用脚本方法调用的额外开销：标准库 IntoIterator 改为执行真实方法体后，短迭代
  的转换成本可测，借用游标的子值状态检查尤其明显。复用类型信息和引用描述符，减少
  调用帧及返回值校验中的临时分配；保留所有权、引用来源与实际方法体语义，不恢复专用 identity 路径。
- 标准库通用 impl 源模板首期限拥有型 receiver；后续若需要借用 receiver 或隐式模块内名称，
  先补全原 place 的借用绑定与定义模块环境，再放开声明校验，不使用临时值槽模拟写回。
- 标准库当前只有无 trait 类型参数的 `Iterator` 默认方法使用生成函数路径；带原生入口的
  比较默认方法继续调用声明的原生实现。若新增带类型参数且无原生入口的 trait 默认方法，
  需先把完整 trait 实例实参贯通调用记录与函数实例化，并覆盖方法泛型参数的作用域隔离。
- 按实际需求评估 `stringify!`：在宏展开期把输入符号转换为字符串，不引入运行时类型反射。

- IO/文件系统与数值、字符串、基础类型、有限实例方法已共用标准库输出转换计划，执行层旧 NativeOutput 已删除，递归 Rust 输出映射已支持计划预留和惰性结果持有。拥有型输入与标量回调已共用标准库 NativeInput/NativeOutput，公开字段 struct/enum 可用显式输入声明组合解码，支持经 Vec 递归。Option/Result 的泛型回调及可变 receiver 已使用具体类型绑定的 Bound 计划和受检往返；后续扩展普通自由函数的可变参数、可变 receiver 内的脚本回调及需要时的惰性迭代器输入能力，不恢复逐 API 的执行层适配。
- Bound 计划当前只在调用上下文内缓存；按性能数据评估更长寿命的缓存及其声明身份隔离。
  `vm-native-number-returns --work 5000 --warmups 3 --iterations 10` 对比本阶段起点
  `059cda4`，本机 release 中位耗时约增加 8%、分配次数约增加 5.7%，峰值存活内存基本
  不变；后续优先评估重复签名绑定、计划构建与声明保留，不通过恢复专用方法分派绕开校验。
  Rust 递归的 Bound 派生尚需间接转换协议，当前明确诊断，普通 IO OutputPlans 的
  Vec/Iter 递归输出不受影响。共享 enum 映射中的固定非 Copy 字段仍需显式借用表示，
  不能以隐式 Clone、单位值占位或延长词法引用生命周期替代。
  普通 enum 方法尚不能仅从预期返回类型补齐新增泛型参数；目前只有回调和工厂入口接收
  该类型见证。扩展时应贯通通用拥有型/共享调用入口，不增加单个方法的适配。

- 游标声明和缓存已降低借用迭代的推进开销；相对 `62039462` 的本机 release 对照中，
  `vm-native-iterator-returns` 耗时约下降 2%～3%、分配字节下降 3.4%。后续继续评估
  生成器显式 `next` 的临时分配（本次增加 1.4%）及 Map tuple/reference 缓存的存活内存
  （显式 `next` 峰值增加约 24 KiB），区分调用转换与缓存生命周期成本。复测入口和边界见
  [迭代基准说明](tools/rils-bench/README.md)；保留真实所有权转移，不恢复隐式 Clone，
  尚不设置性能发布门槛。

- Range 已使用声明驱动的有限原生实例化；构造、Clone、相等、格式化和迭代统一执行标准库 Rust 方法，执行层的整数名单和 Range 专用适配已删除。Formatter 方法、派生 Debug 的字段遍历和格式化能力检查已收拢到标准库；后端通过通用上下文提供受控存储访问和 trait/native 调用。
- Range 的动态步进后端暂缓，优先沿用 Rust 风格的 trait、泛型和现有标准库方法体收拢；不把动态存储协议作为这一阶段的前置条件。
- HashMap/HashSet 和有序集合的键与复制约束已由方法声明提供，前端专用键名单已删除。泛型内联大小依赖已收拢到声明元数据，普通 struct/enum 使用解析后的字段，手写原生句柄显式声明独立布局；源码、外部字节码类型表和宿主直接布局入口已共用依赖检查，用户同名类型不会跳过检查。
- `Add/Sub/Mul/Div/Rem<Rhs>` 和单目 `Neg/Not` 已统一运算符、原生显式调用和泛型 impl 的关联结果；数值受检算法、按位取反与字符串拼接由标准库方法体提供。`PartialEq/PartialOrd<Rhs>` 已统一六种借用比较，父约束保留完整类型参数；组合存储的相等遍历由标准库共享实现。
- 关联常量已统一为声明生成的原生取值调用；后续可增加声明驱动的常量折叠，减少高频读取的调用开销，不能恢复编译器中的逐类型常量值表。
- opaque Rust 包装内部子值的运行时引用遍历仍缺通用访问协议；当前词法限制继续由完整泛型类型参与静态检查，后续扩展不能隐式提升引用生命周期。普通组合值和递归序列按实际子值保留有限的 native 注册；隐藏在 opaque 私有负载中的子值还需要通用访问协议，不能根据泛型名称猜测其注册或无限展开递归类型。

### Analyzer 与编辑器

- 在 VS Code 界面回归 `HashSet<i32>` 行内提示：保持浮窗打开，直接将鼠标从 `HashSet` 移到 `i32`，检查说明是否随之切换。VS Code 的行内提示共用悬停锚点，需跟踪编辑器对相邻片段的刷新行为。

- `ModuleCache` 已将模块级函数体豁免扩展到 `impl` 方法体与内联 `mod`；后续在声明或其位置变化时，按模块依赖进一步缩小失效范围，并测量大型项目的缓存常驻内存、结果复制和项目级调用检查开销。
- 模块及模块层级声明已保留会话内的跨修订身份，删除重建不复用旧 ID；后续按实际增量需求
  扩展局部声明、生成声明及重复 impl 头的精细匹配，缓存必须同时校验修订及依赖，不能只凭 ID 命中。
- 增加 workspace symbol、rename、code action 等常用 LSP 能力。
- 为大型项目建立可重复的解析、索引和补全性能基准。

### 运行时与编译器

- Rust 执行入口已返回 `RilsValue`，原生组合值和集合元素引用可沿布局借用读取，内建集合查询与方法桥接已统一使用受控存储视图；继续检查脚本内部 `ReferenceValue::read`、其他方法分发及宿主边界，消除不必要的拥有型 `Value` 转换。用户结构体映射的 derive 暂缓，后续放入已确定的 `rils_host_macros`，生成临时 Rust 对象的移出、异常恢复和写回代码。`Vec<T>` 的布局提升、索引引用及迭代器创建已移除 `can_read_element` 门槛；迁移内部调用后删除仅供兼容的原始 `Value` 返回入口。
- `Value` 迁移以删除旧表示为阶段终点，交叉影响的构造、存储、调用、引用、返回和宿主接口一起修改；不为维持旧测试增设过渡兼容层。允许中间态测试未迁完，发布前必须恢复完整验证。所有标量、Option/Result、tuple/数组及全部内建集合的旧表示、两种旧 Map/Set 借用迭代器已删除；累计删除 49 项，旧枚举由本轮迁移开始的 52 项降至 3 项。IndexedStorage、FieldSlot、HashKey/KeyIdentity、旧集合 receiver、引用投影及比较路径也已删除。
- OwnedIterator、BorrowedIndexedIterator、BytecodeIterator 已接入 Native 注册，删除对应旧 Value 分支及拥有型迭代器的 Value 缓存；空迭代器和耗尽后的 None 保留元素布局与声明，自定义 Native 描述符、非 Copy 析构和引用来源已有测试。Reference 已接入原生引用叶子布局并删除旧枚举分支；独立引用、容器内引用、解释器/VM 投影、借用模式、Copy 和宿主读取共用原生句柄。十种函数、绑定方法和构造器分支已从 Value 删除，容器编码中的 Callable 枚举也已删除；统一使用 Dynamic callable 句柄，由具体 CallTarget 提供签名、显示及捕获值遍历，后端按具体目标执行。声明绑定已与值槽位分离：TypeDeclarations 拥有声明，名称解析返回 Binding，模块导出保留声明身份；StructType/EnumType/TraitType/TypeAlias/HostType/BuiltinType/Module 已移出 Value，声明无法进入 StorageSlot。Value 当前仅保留 Native/Dynamic/HostObject 三类物理存储。构造器使用 callable 目标，实例只保留布局与声明身份；保留 Value 作为三类存储的统一载体，清理其中残留的旧表示和兼容转换。
- 继续检查局部槽位、VM 寄存器、原生调用和 `RilsValue` 的剩余转换入口；当前统一载体已只有 Native、Dynamic、HostObject 三类，不再依赖旧类型大枚举。
- Vec/Option/Result 快照入口及按标量类型生成的 Option 快照桥接已删除，观察统一使用 with_native_view；继续清理 `ReferenceValue::read` 等拥有型读取入口，并保留声明身份、显式 Copy/Clone、词法来源及失败前状态检查。未能从实参确定的泛型实例、剩余赋值与方法分发边界仍需完整类型见证。
- 已建立原生布局的 Option/Result 在局部槽位赋值、初始化字段和元组/数组元素替换及可变引用写回时保留布局；局部槽位 move 后的重新赋值也保留操作表。声明类型和透明别名已由共享前端解析，跨模块字段及直接 `None` 保留具体类型身份。类型化元组/数组初始化已递归提升内部用户类型的 Option/Result，并保留具体数组元素声明。未标注的局部绑定现使用前端推导类型提升存储；解释器的模块类型已保留完整声明路径，未导入类型、私有字段及前向声明可参与内部布局解析。整体元组/数组替换保留原生描述符并复用消费式转换；旧递归槽位声明已删除；构造及 if/match/block 的直接表达式结果也已按推导类型提升存储。独立用户 struct/enum 已接入原生存储与字段/变体 place；普通 struct/enum 构造已直接写入原生布局；继续迁移剩余方法与词法引用中的旧值适配。
- `rils_value` 已支持内联 Copy、动态 Option/Result、记录、数组及拥有型序列布局。普通独立用户 struct 已按具体类型存入原生布局；嵌套字段 move/恢复、用户方法 receiver 与拥有型/借用 record 模式复用原对象及完整路径，借用模式绑定能观察原字段后续写入。原生集合方法及借用迭代器通过受限可变视图访问字段，避免克隆容器后修改副本。独立 enum 的变体投影、拥有型/借用模式、receiver、Debug 与哈希键已接入原生路径；原生 Option/Result 借用模式已复用活动分支投影，保留原负载与词法来源，Copy 容器按需转移共享所有者；普通 struct/enum、IO 错误和宿主 enum 已移除临时兼容构造；旧 `Value::Struct` / `Value::Enum`、实例包装与记录字段槽位已删除；原生 tuple/数组解码和字段移出已保留原生布局，索引、迭代、数组转 Vec 与嵌套投影均复用原生存储；空数组保留元素声明与 Copy 策略。tuple/数组字面量与默认值也已直接构造原生布局，整数方法的 tuple/Option/Result 输出已统一使用类型化原生构造器；旧 tuple/数组与 Vec 变体及 IndexedStorage 已删除；全部集合旧存储已删除，继续清理快照适配。自定义 Native 负载已由 NativeType 自动注册组合叶子布局及双向拥有型转换，覆盖非 Clone 移动、析构与显式 Copy；原生集合输出已保留执行层描述符上下文，字段移出后保留方法和子值访问注册，声明冲突或未知类型明确报错；后续执行对象迁移不得退回 Unknown 或内嵌 Value。
- 原生字段的消耗式编解码已覆盖基础值、Option、Result、tuple、数组、用户 struct/enum，以及由同一标准库声明生成布局的 Vec、VecDeque、BinaryHeap、HashMap、HashSet、BTreeMap 和 BTreeSet 泛型实例，并验证嵌套用户结构可以直接置于 bytes 中。复合路径已支持 Copy 读取、字段 move 和依照具体布局赋值，执行层可直接在原生记录上编码新值并取回旧负载。引用与函数值现已由执行层注册叶子布局和消费式转换，Copy 保留受管理句柄，原生存储内的引用来源检查遍历存活叶子；宿主布局接口已从 HostType 声明读取 Copy 策略并验证析构。宿主声明上下文已自动贯通解释器、VM、原生构造与 C API 契约加载，保留 Copy 策略、宿主对象身份及枚举 flags。共享执行层已提供声明驱动的原生构造器和 `NativeInstancePlace`，覆盖原生 struct/enum 的字段 move、递归部分 move 检查、恢复、Copy 独立所有者、引用租约与析构；拥有型转换拒绝共享非 Copy 输入。`RilsValue` 的字段与声明查询已直接使用原生路径。普通独立 struct/enum 已贯通这套共享 place；enum 解码保留原生负载与声明元数据，构造器已按完整类型见证直接移入原生字段，泛型调用和返回闭包保留类型绑定；旧名义类型兼容转换已删除，后续迁移其他执行适配器。用户 struct/enum 的 Copy 已统一为显式声明，并检查所有变体字段与嵌套类型；能力随 trait 表保留至 VM 和加载后的字节码，未声明的类型不自动 Copy。后续清理兼容转换与快照适配器沿用这套规则，不能静默回退到 `Value` 负载。
- 完善共享引用权限的静态诊断：显式 `Clone::clone`、UFCS 和导入别名已按标准 trait 身份检查；字节码编译器对模块级泛型自由函数的共享投影和已知逐字段克隆在具体实例化后复查，用户手写 Clone 按方法体检查。继续覆盖泛型方法、局部泛型函数和尚未解析的类型，并保持已有运行时检查。标准库 opaque 值和宿主对象尚无统一子值遍历协议，不能假定运行时能检查其内部引用，需先讨论声明与宿主契约。
- 评估以源码 revision 缓存 entry `DefId` 与每模块 HIR，并为项目分析建立细粒度失效边界。
- **字节码自动裁剪（Tree Shaking / 可达性剔除）**：按根集合区分两类裁剪策略——库与宿主多入口模式保留 `entry` 与所有对外可达 `pub fn`（及关联 trait impl / `static`），仅裁剪不可达私有模块、私有函数与私有类型；闭环可执行模式（如显式 `--prune` 与 `--keep-export` 白名单）仅从入口及指定导出根做完整可达性分析，剔除未引用模块、函数、类型与数据槽并重排索引，复用现有 verifier 校验。
- **面向大型项目（如 Unity）的增量字节码编译**：主仓库已完成三层增量编译（Tier 1 内存与磁盘内容指纹 `.rilbc`/`.rilslib` 产物缓存、持久化前端 `ModuleCache` + `impl` 方法体豁免、Tier 2 进程内逐函数 MIR 缓存、单遍字节码前端分析，以及 CLI `--cache-dir` + write-if-changed）。后续继续演进跨冷启动 CLI 进程的 Tier 2 持久化可重定位单元缓存、按模块签名/类型接口依赖图的细粒度级联失效，以及按预编译 `.rilslib` 分包快速重链。
- 修复多文件 `rils.toml` 项目跨文件固有 `impl` 方法调用的类型推导补齐：`rils_frontend::type_inference::Inferencer::field_type` 当前仅从当前语法单元的 `self.types` 查询固有方法表，尚未回退至跨项目 `declaration_types` 中的 `inherent_methods`（同文件调用与跨文件 trait 方法不受影响）。
- 继续收缩 AST 解释器内剩余的类型兼容检查和名称查找逻辑。已迁入共享 frontend 的部分包括 trait
  impl associated type 声明契约、条件 impl 约束查询、孤儿规则与项目内重复 impl 检查。
  后续仍应每次只迁移一类检查，以解释器/VM 对照测试证明行为不变，不把这项开放式清理作为其他
  feature 分支的退出条件。
- `rils_execution` 与 `rils_value` 已从 `rils_runtime` 抽离，`rils_bytecode` 不再常规依赖 `rils_runtime`，
  根 `rils` 只保留兼容转发层。后续结合 0.5 无 `Value` VM 重构继续收窄 `rils_execution` 的公共边界，
  不允许重新形成跨 crate 的双向依赖。
- 在已有统一指令步数与调用深度预算的基础上，继续增加堆、字符串、容器和宿主调用次数预算。
- 评估常量折叠、无效代码删除、分支简化和寄存器复用，并以基准数据决定是否启用。
- 字节码已支持可选的诊断符号裁剪。记录与枚举的构造和解构已按声明索引寻址。后续把名义类型引用及 trait 分派中仍需使用的内部名称改为受校验的 ID，
  在链接边界解析导入，并保留 Debug 等可观察名称。独立符号文件需要与具体产物严格匹配，
  以便从发布产物恢复指令位置。另完善跨版本兼容策略和 fuzz 覆盖。
- 继续拆分职责过重的 Rust 模块，保持入口文件只包含模块声明、导出和薄入口。
  `rils_runtime::value` 已拆出 hash collection、range、reference 和 display/debug 子模块；后续仅在
  稳定运行时值 crate 边界明确后继续拆分 primitive、aggregate、callable 与 host value 声明。

### 基础类型与标准能力

- 标准库外部专用逻辑收拢：数值/字符串及 Option/Result/Vec 格式化已使用声明旁注册，Box/Rc/Weak 已通过显式 opaque 映射、Cell/RefCell 已通过单值存储声明执行标准库方法体，原生调用入口由声明自动汇集。剩余布局元数据及 opaque 子值遍历见上方“标准库实现继续收拢”，不再维护重复迁移清单。

- Add Rils `Deref` / `DerefMut` support for `Box<T>` so scripts can borrow its child with `*box` and mutate it through a lexical reference. `Box::new` and `into_inner` already move the child through the owned native call bridge.

- `FnOnce`、`FnMut`、`Fn` 的捕获能力与泛型参数消费分析已移到共享前端，解释器和 VM 共用值级能力元数据；Option/Result 方法与导出自由函数已从普通 `Fn*` Rust 实现生成隐藏的可失败桥接。原生回调声明现保留逐参数调用能力，前端和两种执行后端按同一声明检查；继续扩展回调调用的宏改写范围、其他方法 receiver 的原生桥接及引用、容器等值类型转换。
- 完善泛型 trait 身份：普通泛型 trait 实例可作为 bound 使用，同一类型对同一 trait 的不同类型实参可分别实现，限定关联类型与 trait UFCS 路径保留并校验实参，coherence 和方法表按实例身份区分。
- 条件 trait impl、条件 Copy、具体 receiver 的同名成员和泛型函数/方法/别名中的关联投影已接入共享查询；父 trait 方法、关联函数和显式嵌套投影已接入共享继承查询。继续完善泛型聚合字段、关联项约束推导和未限定的链式投影，并设计用户 blanket impl 和更精确的重叠检查。标准库 `Iterator -> IntoIterator` 的 blanket 关系保持声明驱动。
- 增加结构化数值转换错误类型和更完整的浮点转换入口。
- 评估有符号最小值在普通负号表达式中的推导。向 `i8` 参数传入 `-128` 时，正操作数 `128` 会先触发越界诊断，目前可写 `i8::MIN`。调整时需要保留用户定义的 `Neg` 语义。
- 评估 HashMap/HashSet 的借用查询与索引 place，遵守 Rils 引用不能逃逸的规则。
- 对齐临时接收者的自动借用。`map.into_iter().next()` 可在 VM 执行，解释器会报告接收者必须是引用；先绑定为可变局部变量后，两端均可执行。
- 将 VecDeque 和 BinaryHeap 接入借用迭代器，补齐 `iter_mut()`；让 `take/skip/enumerate/map/filter` 等适配器在调用 `next()` 时再计算元素。目前拥有型数组、Vec、VecDeque 和 BinaryHeap 已按需取值，字符串迭代也按需生成元素；默认适配器仍会预先收集结果。
- 补充常用字符串解析、格式化和 Unicode 操作，但不引入隐式深拷贝。

## 新特性

### 语言

- 补齐 `Hasher` 的其他 Rust 风格方法。Debug 派生的同作用域字段检查已由标准库生成器负责，后续结合共享声明解析完善跨模块与 trait 身份验证。

- 模式守卫、或模式、`@` 绑定和更完整的 `..` 模式。
- tuple struct、trait object 和 `where`；默认 trait 方法、普通条件 impl 与函数显式类型实参已支持，剩余泛型边界见上文。
- 带标签的循环控制以及更多宏片段类型、嵌套重复和卫生宏能力。

### 项目与依赖

- 完成 `.rilslib` 的公开声明表和动态链接：源码依赖与二进制依赖必须使用相同的库身份、类型/trait
  语义和符号导入；入口 `.rilbc` 只引用共享库，不内嵌依赖实现，并覆盖缺失库、哈希/ABI 不匹配、
  重复库和跨库 trait impl 冲突。
- 在已有 `rils.toml` 源码路径依赖上扩展二进制依赖声明、workspace 和锁定文件模型。
- 完善已有项目模块图的跨项目身份、循环诊断覆盖和可复现的构建缓存。
- 评估外部 crate 注册、版本解析和离线依赖分发方案。

### 宿主与部署

- 在现有 host value formatter 与文本输出 callback 之上增加日志级别，并允许宿主定制未知
  host type 的 fallback 策略。

- 在保持宿主无关的前提下继续扩展 C ABI 的核心生命周期、值交换和诊断能力。
- 为自动生成的 Unity direct C# handler 增加显式 override 层，使少量需要自定义语义、错误映射或
  性能特化的 Core API 可以替换自动绑定；继续补齐 enum、常量和超过 16 字节的 struct transport，
  无法表达的同签名碰撞仍要求 override 或手写 facade。
- 编译后按实际 host imports 裁剪或外置运行时契约，避免完整 Unity manifest 在每个脚本资产中重复内嵌。
- 将 Unity、UE 等引擎集成维护在各自独立仓库和插件工程中。
- 评估可选 Rust AOT 后端；AOT 不替代字节码验证、能力隔离和资源限制。

## 工具与生态

- 完善 CLI 的项目检查、模块图、Manifest 校验和诊断导出命令。
- 提供标准库 API 目录和由 `rils_builtins` 生成的文档入口。
- 将剩余的模块树与 prelude `.rils` 声明接入 Rust 定义，设计 Analyzer 对新定义的源码导航支持，再统一移除重复语言包。
- 扩展 `decl_rils` 原生桥接，继续统一泛型值、引用、可变 receiver 和回调转换；将现有执行层适配器逐步收回到导出定义附近，并对缺少实现的导出方法报错。
- 已建立独立的 `tools/rils-bench` release 基准工具和 `python tools/benchmark.py` 稳定入口；继续扩展
  解释器、磁盘字节码和 Analyzer 场景，并在基线稳定后建立持续性能回归。
- 增加跨平台原生构建与发布矩阵，并明确各宿主的 ABI/字节码兼容策略。

## 建议迭代拆分

近期顺序：0.5 已完成底层无 `Value` 字节码 VM（线性帧栈、原生容器、静态标准库 ABI）、`VmInstance` 复用、
强类型 Rust 宿主 API 与扩展基准矩阵。后续按主线拆分为独立短分支推进：下游 `rils-capi` / `RilsForUnity`
适配 0.5 raw ABI、用户结构体强类型派生宏、增量模块级失效、`.rilslib` 声明表和链接以及解释器清理各自独立迭代。
源码路径依赖、模块图基础结构及语言包依赖边已存在，后续项目模型工作应聚焦跨项目身份、二进制依赖、workspace/lockfile 和缓存边界。

以下工作存在依赖关系，但不应继续堆叠在同一个长期 feature 分支中。每组应从最新版本分支拉出
独立短分支，满足本组验收条件后及时合回：

1. Analyzer 语义查询：基于已有共享导出查询和声明身份，分别实现 rename
   和 workspace symbol。
2. Frontend 增量缓存：以 source revision 缓存 entry `DefId`、项目分析和每模块 HIR，明确依赖图
   失效规则。
3. 模块与 crate 职责拆分：根 facade、`rils_runtime` 和 `rils_bytecode` 已完成首轮拆分；后续以
   独立分支收窄共享支持接口和项目 driver，不在同一分支混入新语义。
4. 解释器语义收缩：逐类迁移剩余类型、trait 和名称查找，保留动态宿主注册所需的运行时防御。
5. 库链接与依赖：单独设计并实现 `.rilslib` 声明表、稳定库身份、外部符号链接以及 workspace/
   lockfile；不得混入解释器清理或 VM 性能优化。

正确性修复优先于缓存、性能和新语法；大文件机械拆分应避开同一模块正在进行语义变更的分支。

## 记录规则

- 新条目应说明用户场景、影响范围和必要的兼容性约束。
- 设计尚未确定时记录候选方案，不把讨论稿当作语言规范。
- 能力完成后更新对应的正式文档、变更日志和测试，并从本文件移除。
