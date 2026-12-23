# gpui-markdown-editor

[English](./README.md)

面向 [GPUI](https://gpui.rs) 生态的开源内联所见即所得（**Typora / Obsidian Live Preview** 风格）Markdown 编辑与渲染支持库。

## 核心特性

- **单画布内联即时渲染**：实时渲染 H1~H6 标题、**加粗**、*斜体*、~~删除线~~、`行内代码`、链接、无序/有序列表、可点击切换的 GFM 任务列表（`- [ ]` / `- [x]`）、引用块、分割线与围栏代码块。
- **光标感知的语法显隐**：当光标、选区或输入法组合区进入对应语法块/行内标记时，自动显现原始 Markdown 符号（`# `、`**`、`` ` ``、`[文本](链接)`）；移出后自动折叠隐藏。
- **完整编辑与中文 IME 体验**：基于 `ropey` 的文本缓冲、严格 UTF-8/UTF-16 偏移换算的原生中文 IME 组合输入、跨行选区与复制粘贴、撤销/重做、软换行、列表 Enter 智能续行、可选行号与快捷键。
- **主题与样式 Token 可定制**：内置 `MarkdownTheme::light()` 与 `MarkdownTheme::dark()` 预设，支持完整配色、字体、标题字号阶梯与间距定制。
- **清晰解耦的 Crate 架构**：
  - `gpui-markdown-core`：纯 Rust 文档引擎、Rope 缓冲、CommonMark/GFM 解析与双向视觉投影（零 GPUI 依赖）。
  - `gpui-markdown-editor`：GPUI 视图、自定义 `Element` 与 `EntityInputHandler`。默认支持 crates.io 上游 `gpui = "0.3"`，同时提供可选 `gpui-pre` feature 便于接入 `gpui-kit` / `gpui-component` 生态。

## 快速体验

运行内置桌面 Demo：

```bash
cargo run -p desktop-demo
```

运行核心引擎单元测试：

```bash
cargo test -p gpui-markdown-core
```

## 开源协议

采用 [MIT](./LICENSE-MIT) 或 [Apache-2.0](./LICENSE-APACHE) 双协议开源。
