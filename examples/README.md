# Rils 示例

示例分为两类：单文件示例用于聚焦一组紧密相关的语言能力；项目示例使用 `rils.toml` 和多文件
模块布局，展示更接近真实工程的领域建模与数据处理。除明确涉及文件系统的示例外，仓库测试会
同时在 AST 解释器和字节码 VM 中运行示例，并检查固定返回值。

## 单文件示例

| 示例 | 目标 | 预期返回值 |
| --- | --- | ---: |
| `hello.rils` | 函数、循环、断言和基础输出 | `720` |
| `collections_and_closures.rils` | 数组、Vec、索引引用、闭包捕获和拥有型迭代 | `42` |
| `domain_model.rils` | 泛型 struct、trait/UFCS、enum pattern 和类型别名 | `42` |
| `fallible_pipeline.rils` | `Option`、`Result`、`?` 和错误分支匹配 | `42` |
| `iterators.rils` | 自定义 `Iterator`/`IntoIterator` 与 Range | `20` |
| `macros.rils` | expr/ident fragment 和宏重复展开 | `42` |
| `references.rils` | 字段 place、可变借用隐式 reborrow 和显式 Clone | `7` |
| `standard_fs.rils` | `std::fs` 能力授权和结构化 IO 错误 | 文件往返 |

运行单文件示例：

```console
rils run examples/domain_model.rils
```

`standard_fs.rils` 会在当前目录短暂创建并删除 `rils-standard-library-example.txt`，因此自动测试只
验证其能够编译，不执行文件系统副作用。

## 项目示例

### base64

把同一份二进制附件（十六进制 `FB FF 00 FA`）嵌入 data URL、放进下载路径、写入使用自定义字母表的设备报文。运行入口会打印三种表示，并逐个解码、核对原始字节。[示例入口](base64/src/main.rils)

```console
rils run examples/base64
```

```text
data:application/octet-stream;base64,+/8A+g==
/attachments/-_8A-g
device payload: .~y0.W==
```

`standard()` 使用标准字母表，尾组按需补 `=`。`url_safe()` 选用 `-` 和 `_`，这个下载路径约定省略填充。接入其他协议时，可以用 `with_alphabet(table, Padding::Required)` 或 `Padding::Omitted` 独立选择填充规则。表中依次列出数值 0 至 63 对应的符号，必须是互不重复、排除空格和 `=` 的可打印 ASCII 字符。[编解码实现](base64/src/codec.rils)

`encode` 接受字节切片，固定数组和 `Vec<u8>` 都可以直接借用。处理文本时，可用 `text.bytes().collect_vec()` 取得 UTF-8 字节。`decode` 返回 `Result<Vec<u8>, &str>`，可用 `?` 向上传递非法字符、填充错误或非零末尾填充位等错误。示例覆盖空输入及各种尾组长度。[验证用例](base64/src/vectors.rils) · [RFC 4648 测试向量](https://www.rfc-editor.org/rfc/rfc4648.html#section-10)

### cli

声明式命令行参数解析库与自测示例，采用双目标项目结构（`lib.rils` + `main.rils`），支持布尔开关、短参数合并（`-nv`）、单值/多值选项（`--opt val` 与 `--opt=val`）、默认值、枚举白名单校验（`option_choices`）、位置参数、`--` 透传分隔符及自动对齐的 `-h` / `--help` 文本生成，已被 [tools/rils-scripts](../tools/rils-scripts/README.md) 作为路径依赖直接复用：

```text
cli/
├── rils.toml
└── src/
    ├── lib.rils     # 库根导出（App、Matches、ParseOutcome）
    ├── spec.rils    # 链式声明构造器与帮助文本排版
    ├── parser.rils  # 命令行参数解析、校验与结果查询
    └── main.rils    # 自测入口（消费自身 cli 库）
```

```console
rils run examples/cli
```

入口验证正常解析路径、帮助渲染与典型非法参数错误，返回 `42`。

### color

参考 Rust Linebender `color` crate 实现的轻量级纯 Rils 色彩库与自测示例，采用双目标结构（`lib.rils` + `main.rils`），支持静态类型化的 `AlphaColor<CS>` / `OpaqueColor<CS>` / `PremulColor<CS>`（覆盖 `Srgb`、`LinearSrgb`、`DisplayP3`、`XyzD65`、`Hsl`、`Hsv`、`Oklab`、`Oklch`）、`DynamicColor` 跨色彩空间转换与 CSS Color 4 插值、`parse_color` 解析、`Rgba8` 位打包与 24-bit ANSI 真彩色输出以及 WCAG 2.1 对比度计算：

```text
color/
├── rils.toml
└── src/
    ├── lib.rils            # 库根重导出与包级文档
    ├── alpha_color.rils    # AlphaColor / OpaqueColor / PremulColor 静态色彩类型
    ├── color_space.rils    # 色彩空间 trait、转换矩阵与色相插值
    ├── dynamic_color.rils  # DynamicColor 动态色彩转换与缺失分量处理
    ├── flags.rils          # Missing 位集与色彩名称标记
    ├── math.rils           # 浮点辅助函数
    ├── palette.rils        # CSS 命名色表与常用构造器
    ├── parse.rils          # CSS Color 4 字符串解析与 From<ParseError> for string
    ├── rgba8.rils          # Rgba8 / PremulRgba8 打包与 ANSI 真彩色转义
    └── main.rils           # 自测入口（消费自身 color 库）
```

```console
rils run examples/color
```

入口覆盖位集、8-bit 打包/预乘、8 个色彩空间往返转换、CSS 字符串解析、Oklch 插值与 WCAG 对比度校验，返回 `Ok(())`。

### json

基于索引节点池（`Vec<JsonNode>`）实现的 RFC 8259 JSON 解析库与自测示例，采用双目标项目结构（`lib.rils` + `main.rils`），既可以直接运行演示，也可以作为路径依赖被其他 Rils 项目（如 [tools/rils-scripts](../tools/rils-scripts/README.md)）引用：

```text
json/
├── rils.toml
└── src/
    ├── lib.rils        # 库根导出（JsonDoc、JsonNode、parse、stringify、stringify_pretty）
    ├── dom.rils        # 节点模型、类型化访问器与原地修改接口
    ├── parser.rils     # 递归下降解析、字符串转义与 UTF-16 代理对解码
    ├── writer.rils     # 紧凑与缩进格式化序列化（键名有序）
    └── main.rils       # 自测入口（消费自身 json 库）
```

```console
rils run examples/json
```

入口覆盖对象、数组、数值、布尔、`null`、转义与代理对以及典型错误输入，返回解析出的节点数 `12`。

### minigrep

组合依赖 `examples/cli` 与 `examples/color` 的命令行文本搜索示例，支持大小写敏感/忽略大小写（`-i` 或环境变量 `IGNORE_CASE`）、反向匹配（`-v`）、1-based 行号开关（`-N`）、仅统计匹配行数（`-c`）与可自定义 CSS 高亮色（`--highlight`）的 24-bit ANSI 真彩色输出：

```text
minigrep/
├── rils.toml         # 声明对 ../cli 与 ../color 的路径依赖
└── src/
    ├── lib.rils      # 搜索核心、CLI 规格、ANSI 高亮与内置自测
    └── main.rils     # 读取 std::env::args() 并分派自测或真实文件搜索
```

```console
# 无参数运行内置自测（确定性，无磁盘副作用）
rils run examples/minigrep

# 搜索指定文件（支持 -i / -v / -c / --highlight / --help）
rils run examples/minigrep -- -i --highlight coral "fn " examples/minigrep/src/lib.rils
```

无参数运行时执行内置内存自测并返回 `Ok(())`。

### task_board

从任务看板服务提取的领域逻辑，覆盖跨模块名义类型、trait 评分策略、消费式汇总、可变 facade、
Default 派生和报告输出：

```text
task_board/
├── rils.toml
└── src/
    ├── domain.rils   # Task、Priority、TaskState 与 Scored
    ├── kanban.rils   # Board 聚合与 Summary
    ├── limits.rils   # 容量策略
    ├── logbook.rils  # 输出与稳定校验值
    └── main.rils     # 组合入口
```

```console
rils run examples/task_board
```

入口返回 `1222`。

### telemetry_pipeline

从遥测采集流水线提取的批处理逻辑，覆盖自定义迭代器、事件 enum、Vec、`Result` 传播、Default
聚合状态和成功/失败批次：

```text
telemetry_pipeline/
├── rils.toml
└── src/
    ├── event.rils      # 事件模型与构造 facade
    ├── generator.rils  # Window 与 SampleRange
    ├── ingest.rils     # Metrics 和可失败聚合
    └── main.rils       # 批次生成与校验入口
```

```console
rils run examples/telemetry_pipeline
```

入口返回 `7703`。

### toml

基于索引节点池（`Vec<TomlNode>`）实现的 TOML 解析库与自测示例，采用双目标项目结构（`lib.rils` + `main.rils`），支持标准表、数组表（`[[test]]`）、内联表、点分键、多行数组、基本/字面字符串与注释，已被 [tools/rils-scripts](../tools/rils-scripts/README.md) 用于解析工作区 `Cargo.toml`：

```text
toml/
├── rils.toml
└── src/
    ├── lib.rils     # 库根导出（TomlDoc、TomlNode、parse）
    ├── dom.rils     # 节点模型与类型化访问器
    ├── parser.rils  # 递归下降解析器
    └── main.rils    # 自测入口（消费自身 toml 库）
```

```console
rils run examples/toml
```

入口解析示例 `Cargo.toml` 清单并校验非法 TOML 错误路径，返回节点数 `23`。

## 维护原则

- 只展示一个局部语法点时使用单文件；需要多个职责协作时创建标准 Rils 项目。
- 项目示例按领域职责拆分模块，`main.rils` 只负责组合和最终验证。
- 确定性示例必须给出稳定返回值，并同时经过解释器和 VM；有外部副作用的示例至少通过编译验证。
- 新示例优先提取真实工程中的数据流、状态转换或领域规则，不把互不相关的语法机械堆在一个文件里。
