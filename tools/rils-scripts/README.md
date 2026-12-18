# rils-scripts

使用 Rils 编写的仓库辅助工具脚本集合，集中在一个 Rils 项目中以便复用公共辅助模块与本地依赖包（例如 `examples/cli`、`examples/json`、`examples/toml`）。

## 运行方式

通过统一入口按子命令分发：

```console
rils run tools/rils-scripts -- --help
rils run tools/rils-scripts -- benchmark --suite smoke
rils run tools/rils-scripts -- generate-test-suites --check
rils run tools/rils-scripts -- release-rils --allow-dirty --plan
rils run tools/rils-scripts -- release-vscode --allow-dirty --plan
```

## 目录结构

```text
tools/rils-scripts/
├── rils.toml
└── src/
    ├── lib.rils                   # 模块导出与共享入口
    ├── common.rils                # 仓库根目录定位、PATH/CMD 命令查找、目录复制、ZIP 校验与 Git 辅助
    ├── benchmark.rils             # 性能基准运行、suite 聚合与基线 JSON 对比入口（含 benchmark/* 子模块与 --self-test）
    ├── generate_test_suites.rils  # 共享集成测试套件生成与校验（复用 examples/toml）
    ├── release_rils.rils          # release-rils 实现（复用 examples/json，含 --self-test）
    ├── release_vscode.rils        # release-vscode 实现（复用 examples/json 与纯 Rils ZIP 校验）
    └── main.rils                  # 统一子命令分发入口
```

## 新增工具脚本

1. 在 `src/` 下新增功能模块（例如 `src/my_tool.rils`），在 `src/lib.rils` 导出 `pub mod my_tool;`；
2. 在 `src/main.rils` 注册对应子命令。
