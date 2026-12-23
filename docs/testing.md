# 开发与测试

普通集成测试按 crate 共用 `tests/integration.rs` 入口，各用例仍保留在原来的
`tests/*.rs` 模块中。相关测试共享一个可执行文件，避免每个文件都重复链接依赖和生成调试符号。
单元测试继续使用 crate 自身的测试入口。

## 复用构建产物

从仓库根目录运行测试，沿用同一 Cargo profile、target directory 和 feature 配置。
日常修改先运行涉及的模块，再在收尾时运行工作区检查；无需为每条测试创建临时工程或独立
target directory。优先保留 `--workspace`，用测试名称筛选执行范围：

```sh
# 只运行共享入口里的 native_string 模块；复用工作区构建
cargo test --workspace --test integration native_string::

# 执行所有共用 integration 入口的测试
cargo test --workspace --test integration

# 筛选单元测试时也保留工作区依赖图
cargo test --workspace native_input::

# 查看共享入口里的用例
cargo test --workspace --test integration -- --list
```

单独使用 `-p rils_execution` 仍然有效，但包选择可能改变依赖的 feature 合并结果和构建指纹。
本次验证中，在工作区回归后改用 `-p` 重新编译了五个 crate；保留 `--workspace` 并筛选
`native_string::` 则直接复用了同一批测试程序，没有重新编译。日常不要反复切换这两种范围。

旧的 `--test native_string` 等文件名入口已合并为 `--test integration`，原文件名成为测试名称的
模块前缀。只包含一个集成入口的 crate 保留原入口名称。

少数宏契约测试需要用 `extern crate self as ...` 模拟不同的 crate，或在 crate 根提供声明
模型，验证生成代码的绝对路径。这些用例在 `rils_stdlib_macros`、`rils_builtins` 和
`rils_stdlib` 的 `Cargo.toml` 中显式保留独立入口；普通测试仍共用 `integration`。

## 添加用例

在已有模块里添加测试不需要调整入口。新增或删除 `tests/*.rs` 文件后，从仓库根目录运行：

```sh
rils run tools/rils-scripts -- generate-test-suites
rils run tools/rils-scripts -- generate-test-suites --check
```

生成器根据各 crate 的测试文件及显式独立入口更新模块清单，忽略 `fixtures/`、`unit/` 等子目录。
共享入口的 crate 设置 `autotests = false`，避免 Cargo 同时把模块编译为独立测试程序。
CI 检查生成结果，防止新文件遗漏注册。新增 crate 时，应在其清单中声明
`tests/integration.rs` 入口并关闭自动发现，再运行生成器。

收尾检查使用正常的共享构建目录：

```sh
rils run tools/rils-scripts -- generate-test-suites --check
cargo fmt --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python -m unittest discover -s tools/tests
```

性能验证继续使用 [release benchmark](../tools/rils-bench/README.md)，不要用 debug 测试耗时
判断运行时性能。测试入口合并不改变 release profile，也不降低测试的覆盖范围。
