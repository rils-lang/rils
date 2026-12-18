# rils-scripts

使用 Rils 编写的仓库辅助工具脚本集合，集中在一个 Rils 项目中以便复用公共辅助模块与本地依赖包（例如 `examples/json`）。

## 运行方式

通过统一入口按子命令分发：

```console
rils run tools/rils-scripts -- --help
rils run tools/rils-scripts -- release-rils --allow-dirty --plan
```

也可以直接运行 `src/bin/` 下的独立薄入口脚本：

```console
rils run tools/rils-scripts/src/bin/release_rils.rils -- --allow-dirty --plan
```

## 目录结构

```text
tools/rils-scripts/
├── rils.toml
└── src/
    ├── lib.rils               # 模块导出与共享入口
    ├── common.rils            # 仓库根目录定位、PATH 命令查找、子进程与 Git 辅助
    ├── release_rils.rils      # release-rils 实现（复用 examples/json）
    ├── main.rils              # 统一子命令分发入口
    └── bin/
        └── release_rils.rils  # 独立直跑薄脚本入口
```

## 新增工具脚本

1. 在 `src/` 下新增功能模块（例如 `src/my_tool.rils`），在 `src/lib.rils` 导出 `pub mod my_tool;`；
2. 在 `src/main.rils` 注册对应子命令；
3. 如需支持直接传文件路径运行，可在 `src/bin/my_tool.rils` 添加薄 script 入口调用 `rils_scripts::my_tool::run(...)`。
