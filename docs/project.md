# 项目模型

Rils 项目通过项目根目录的 `rils.toml` 描述脚本根目录、项目名称、依赖和宿主 Manifest。项目模型
为跨文件模块解析、Analyzer 和宿主库依赖保留稳定边界。依赖库和 Unity 打包规则见
[项目依赖与打包](project-dependencies-and-packaging.md)。

## 配置

```toml
[project]
name = "game_scripts"
src = "Assets/Res/rils-script"

[dependencies.rils_for_unity]
path = "Packages/com.rils-lang.rils-for-unity/Runtime/Rils"
prelude = true

[host]
manifest_dirs = [".rils/manifest"]
capabilities = ["game::time"]
```

`name` 是项目对外的逻辑名称；`src` 可以使用字符串指定一个脚本根目录，也可以使用字符串列表指定多个脚本根目录。脚本根目录下
的库文件按相对路径映射为模块：`gameplay/player.rils` 对应 `gameplay::player`，目录模块使用
`mod.rils`。项目中的脚本不需要通过外部 `mod name;` 互相挂接。

## 入口与路径

源码沿用 `.rils` 后缀。文件最外层只有函数、类型、trait、impl、模块、导入或 `const`、`static` 等数据声明时是 **lib**。含有顶层 `let`、表达式或控制流的文件是 **script**。

| 操作 | 入口选择 |
| --- | --- |
| 在项目目录运行 `rils run` | 运行源码根下的 `main.rils`。缺少该文件会报错；多个根提供同一模块路径时，诊断列出冲突文件。可通过 `rils run [PATH] -- <args...>` 向 `std::env::args()` 透传命令行参数。 |
| `rils run src/tools/seed.rils` | 运行指定文件。script 从上到下执行，尾表达式为结果；lib 调用该文件自己声明的零参数、无泛型 `fn main()`。 |
| `rils compile` / `rils compile .` | 编译项目源码根下的 `main.rils`，默认在项目目录输出 `<project_name>.rilsbc`（无 `rils.toml` 时输出 `main.rilsbc`）；也可传入具体 `.rils` 文件或 `rils.toml`。 |
| 导入文件模块 | 只能导入 lib。带 `main` 的 lib 也可以导入，导入不会调用 `main`。 |
| 编译宿主资产 | 没有 `main` 的 lib 也能编译、加载、按名调用导出函数；直接执行该资产会报缺少入口。 |

同一项目可以放多个 script，选择一个入口只运行该 script。script 中可以定义辅助函数。顶层 `let` 是该次执行的局部变量，普通函数通过参数取得它。一个文件同时包含可执行顶层语句和 `fn main()` 会报错。迁移旧的 `fn main() { ... }` 加末行 `main()` 时，删除末行即可。

没有默认入口的项目仍可作为库打包，也可通过 `[lib]` 显式声明库项目。模块引用支持：

- `crate::`：项目脚本根；
- `self::`：当前模块；
- `super::`：父模块；
- 普通路径：按当前模块和项目根进行解析。

`use` 支持单项、别名、通配和递归分组，例如：

```rils
use crate::api::*;
use crate::api::{Client, model::{User, Role}};
```

公开可见性由 `pub` 控制。Analyzer、编译器和项目加载使用同一模块路径规则。

## Host Manifest

项目可以在 `.rils/manifest/` 下按模块保存多个 `.rilshm` fragment，工具会按稳定顺序加载并
合并它们。依赖库包自身的 `rils.toml` 也可以通过 `[host]`（或依赖根下的默认 `.rils/manifest/`）
贡献 `.rilshm` 契约与 `capabilities` 声明；加载主项目时会自动合并依赖贡献的 Manifest 并汇总
`required_capabilities()`，同时保持“声明不等于授权”——运行时仍须由宿主显式授予 capability。
需要单文件部署时可显式执行 Manifest link；JSON 只作为显式交换格式，不是运行时
默认产物。Manifest 的二进制布局见 [Host Manifest](capi/host-manifest.md)。

## 无项目配置时

没有 `rils.toml` 时，Rils 保留兼容加载规则：入口 `name.rils` 可以递归加载同目录的
`name/mod.rils` 以及显式声明的旧式模块文件。新项目推荐始终提供 `rils.toml`，以获得稳定的
项目根、模块身份和跨文件诊断。
