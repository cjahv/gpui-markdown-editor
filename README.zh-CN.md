# gpui-markdown-editor

[![CI](https://github.com/cjahv/gpui-markdown-editor/actions/workflows/ci.yml/badge.svg)](https://github.com/cjahv/gpui-markdown-editor/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](./LICENSE-MIT)
[![Rust Edition 2024](https://img.shields.io/badge/rust-2024%20edition-orange.svg)](https://www.rust-lang.org)

[English](./README.md) | [更新日志](./CHANGELOG.md)

面向 [GPUI](https://gpui.rs) 生态的开源内联所见即所得（**Typora / Obsidian Live Preview** 风格）Markdown 编辑与渲染支持库。

<p align="center">
  <img src="./assets/demo.gif" alt="gpui-markdown-editor 即时预览演示" width="800" />
</p>

| 亮色主题 | 暗色主题 |
| :---: | :---: |
| ![亮色主题](./assets/preview-light.png) | ![暗色主题](./assets/preview-dark.png) |

## 核心特性

- **单画布内联即时渲染**：实时渲染 H1~H6 标题、**加粗**、*斜体*、~~删除线~~、`行内代码`、链接、无序/有序列表、可点击切换的 GFM 任务列表（`- [ ]` / `- [x]`）、引用块、分割线、GFM 表格与围栏代码块。
- **光标感知显隐与点击防抖**：光标、选区或输入法组合区进入语法块/行内标记时自动展开原始 Markdown 符号，离开后自动折叠；支持同一块内前序已展开行内元素保持稳定，以及点击定位防抖（避免光标跑偏或文档跳动）。
- **可选代码块语法高亮**：开启 `syntax-highlight` 特性（基于纯 Rust `syntect` `default-fancy`，无 C 依赖）即可在亮/暗主题下按语言高亮围栏代码块。
- **完整编辑与中文 IME 体验**：基于 `ropey` 的文本缓冲、严格 UTF-8/UTF-16 偏移换算的原生中文 IME 组合输入、跨行选区与复制粘贴、撤销/重做、软换行、列表 Enter 智能续行、`Tab` / `Shift+Tab` 缩进、可选行号与快捷键。
- **高性能引擎**：单行增量解析、纯文本快速路径、按行投影与排版缓存（`LineShapeCache`）以及 `O(log N)` 二分命中与视口裁剪。
- **清晰解耦的 Crate 架构**：
  - `gpui-markdown-core`：纯 Rust 文档引擎、Rope 缓冲、CommonMark/GFM 解析与双向视觉投影（零 GPUI 依赖）。
  - `gpui-markdown-editor`：GPUI `Entity`、自定义 `Element`、`EntityInputHandler` 与主题系统（内置 `MarkdownTheme::light()` / `MarkdownTheme::dark()`）。

## 安装引入

在你的 `Cargo.toml` 中添加依赖：

```toml
[dependencies]
gpui = "0.3"
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0" }
```

开启代码块语法高亮：

```toml
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0", features = ["syntax-highlight"] }
```

配合 `gpui-pre` 使用（适配 `gpui-kit` / `gpui-component` 生态）：

```toml
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0", default-features = false, features = ["gpui-pre"] }
```

仅使用无 UI 的纯 Rust 核心引擎：

```toml
gpui-markdown-core = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0" }
```

## Feature 说明（`gpui-markdown-editor`）

| Feature | 默认开启 | 说明 |
|---|---|---|
| `gpui-upstream` | 是 | 使用 crates.io 上游 `gpui = "0.3"` |
| `gpui-pre` | 否 | 使用 `gpui-pre = "0.3"`（启用时需设置 `default-features = false`） |
| `syntax-highlight` | 否 | 启用基于 `syntect` 的围栏代码块语法高亮 |

## 快速上手

### 1. 运行内置桌面 Demo

```bash
cargo run -p desktop-demo
```

### 2. 嵌入到 GPUI 应用

```rust
use gpui::{Context, Entity, Window, div, prelude::*};
use gpui_markdown_editor::{
    EditorOptions, MarkdownEditor, MarkdownTheme, bind_default_keybindings,
};

// 在应用启动阶段（Application::new().run(|cx| { ... })）调用一次：
// bind_default_keybindings(cx);

struct MyView {
    editor: Entity<MarkdownEditor>,
}

impl MyView {
    fn new(cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            MarkdownEditor::new("# 你好 **GPUI**\n\n- [ ] 体验即时预览", cx)
                .with_theme(MarkdownTheme::light())
                .with_options(EditorOptions {
                    show_line_numbers: false,
                    highlight_active_line: true,
                    read_only: false,
                })
                .on_change(|markdown, _window, _cx| {
                    let _ = markdown;
                })
                .on_link_click(|url, _window, _cx| {
                    let _ = url;
                })
                .on_find(|_window, _cx| {
                    // 在宿主应用中打开或聚焦自定义查找栏，并配合
                    // `set_search_query` / `next_search_match` / `prev_search_match` / `clear_search` 使用。
                })
        });
        Self { editor }
    }
}

impl Render for MyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}
```

### 常用运行时方法

- `editor.read(cx).text()` — 获取当前完整 Markdown 原文
- `editor.update(cx, |e, cx| e.set_text(md, cx))` — 替换编辑器文本内容（`set_text_preserving_scroll` 可保持当前滚动位置）
- `editor.update(cx, |e, cx| e.set_theme(MarkdownTheme::dark(), cx))` — 动态切换主题
- `editor.update(cx, |e, cx| e.set_show_line_numbers(true, cx))` — 切换行号显示
- `editor.update(cx, |e, cx| e.set_search_query("query", false, cx))` — 高亮全部匹配并跳转到最近命中项（推荐配合 `.on_find(|window, cx| ...)` 注入宿主风格查找条，以及 `next_search_match` / `prev_search_match` / `clear_search`；未注册 `on_find` 时 `Find` 会向上传播给宿主外层快捷键处理，`FindNext` / `FindPrevious` 仍可跳转已有搜索匹配）

## 默认快捷键

| 操作 | macOS | Windows / Linux |
|---|---|---|
| 查找（触发 `.on_find`） | `Cmd+F` | `Ctrl+F` |
| 查找下一个 / 上一个 | `Cmd+G` / `Cmd+Shift+G`（`F3` / `Shift+F3`） | `Ctrl+G` / `Ctrl+Shift+G`（`F3` / `Shift+F3`） |
| 加粗 / 斜体 / 行内代码 | `Cmd+B` / `Cmd+I` / `Cmd+E` | `Ctrl+B` / `Ctrl+I` / `Ctrl+E` |
| 删除线 | `Cmd+Shift+X` | `Ctrl+Shift+X` |
| 撤销 / 重做 | `Cmd+Z` / `Cmd+Shift+Z` | `Ctrl+Z` / `Ctrl+Shift+Z` |
| 复制 / 剪切 / 粘贴 / 全选 | `Cmd+C` / `X` / `V` / `A` | `Ctrl+C` / `X` / `V` / `A` |
| 缩进 / 反缩进 | `Tab` / `Shift+Tab` | `Tab` / `Shift+Tab` |
| 打开链接 | `Cmd+Click` | `Ctrl+Click` |

## 开源协议

采用 [MIT](./LICENSE-MIT) 或 [Apache-2.0](./LICENSE-APACHE) 双协议开源。
