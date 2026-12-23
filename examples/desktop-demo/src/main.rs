use gpui::{
    App, Bounds, Context, Entity, Focusable, FontWeight, SharedString, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use gpui_markdown_editor::{MarkdownEditor, MarkdownTheme, bind_default_keybindings};
use gpui_platform::application;

const SAMPLE_MARKDOWN: &str = r##"# GPUI Markdown Editor

欢迎体验 **gpui-markdown-editor** —— 一个面向 GPUI 生态的 *Live Preview* 内联所见即所得 Markdown 编辑器。

将光标移入任意语法块（例如 **加粗**、*斜体*、~~删除线~~、`行内代码` 或 [GPUI 官网](https://gpui.rs)），原始 Markdown 符号会自动显现；移出后自动折叠隐藏。

## 核心特性

- [x] 单画布内联即时渲染（Typora / Obsidian 风格）
- [x] 完整中文 IME 组合输入与选区复制粘贴
- [ ] 点击此复选框试试直接切换任务状态
- [ ] 使用 `Cmd/Ctrl + B / I / E` 快速包裹选中文本

### 列表与引用

1. 支持有序列表与 Enter 智能续行
2. 支持无序列表与多级嵌套引用
3. 支持可选行号、软换行与主题切换

> 提示：按住 `Cmd`（macOS）或 `Ctrl`（Windows/Linux）点击链接 [GitHub](https://github.com/cjahv/gpui-markdown-editor) 可触发链接回调。

### GFM 表格

| 功能模块 | 状态 | 说明 |
| :--- | :---: | ---: |
| 行内 Live Preview | 已完成 | 光标移入自动显现标记 |
| 中文 IME 组合输入 | 已完成 | UTF-8/UTF-16 精准映射 |
| GFM 表格与缩进 | 已完成 | 支持 `Tab` / `Shift-Tab` |

---

```rust
use gpui_markdown_editor::{MarkdownEditor, MarkdownTheme};

let editor = cx.new(|cx| MarkdownEditor::new("# Hello **GPUI**", cx));
```

试着在这里自由输入中文或 Markdown 语法吧！
"##;

struct DemoApp {
    editor: Entity<MarkdownEditor>,
    dark_mode: bool,
    show_line_numbers: bool,
    status_note: SharedString,
}

impl DemoApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak_self = cx.weak_entity();
        let editor = cx.new(|cx| {
            MarkdownEditor::new(SAMPLE_MARKDOWN, cx)
                .with_theme(MarkdownTheme::light())
                .on_link_click(move |url, _window, cx| {
                    let msg: SharedString = format!("Link clicked: {url}").into();
                    let _ = weak_self.update(cx, |this, cx| {
                        this.status_note = msg;
                        cx.notify();
                    });
                })
        });

        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);

        Self {
            editor,
            dark_mode: false,
            show_line_numbers: false,
            status_note: "Click any Markdown syntax to reveal raw markers".into(),
        }
    }

    fn toggle_theme(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let theme = if self.dark_mode {
            MarkdownTheme::dark()
        } else {
            MarkdownTheme::light()
        };
        self.editor.update(cx, |ed, cx| ed.set_theme(theme, cx));
        cx.notify();
    }

    fn toggle_line_numbers(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.show_line_numbers = !self.show_line_numbers;
        let show = self.show_line_numbers;
        self.editor
            .update(cx, |ed, cx| ed.set_show_line_numbers(show, cx));
        cx.notify();
    }
}

impl Render for DemoApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bar_bg, bar_border, text_color, btn_bg, btn_hover) = if self.dark_mode {
            (
                rgb(0x1c2128),
                rgb(0x30363d),
                rgb(0xe6edf3),
                rgb(0x2d333b),
                rgb(0x373e47),
            )
        } else {
            (
                rgb(0xf6f8fa),
                rgb(0xd0d7de),
                rgb(0x1f2328),
                rgb(0xffffff),
                rgb(0xebeff3),
            )
        };

        let line_count = self.editor.read(cx).state().buffer().line_count();
        let char_count = self.editor.read(cx).text().chars().count();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(if self.dark_mode {
                rgb(0x14161a)
            } else {
                rgb(0xffffff)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(44.0))
                    .px(px(16.0))
                    .bg(bar_bg)
                    .border_b_1()
                    .border_color(bar_border)
                    .text_sm()
                    .text_color(text_color)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("GPUI Markdown Editor"),
                            )
                            .child(div().text_xs().opacity(0.7).child(self.status_note.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_xs()
                                    .opacity(0.65)
                                    .mr(px(8.0))
                                    .child(format!("{line_count} lines · {char_count} chars")),
                            )
                            .child(
                                div()
                                    .id("toggle-line-numbers")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(btn_bg)
                                    .hover(move |s| s.bg(btn_hover))
                                    .border_1()
                                    .border_color(bar_border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_line_numbers(window, cx);
                                    }))
                                    .child(if self.show_line_numbers {
                                        "Line Numbers: ON"
                                    } else {
                                        "Line Numbers: OFF"
                                    }),
                            )
                            .child(
                                div()
                                    .id("toggle-theme")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(btn_bg)
                                    .hover(move |s| s.bg(btn_hover))
                                    .border_1()
                                    .border_color(bar_border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_theme(window, cx);
                                    }))
                                    .child(if self.dark_mode {
                                        "Theme: Dark"
                                    } else {
                                        "Theme: Light"
                                    }),
                            ),
                    ),
            )
            .child(div().flex_1().size_full().child(self.editor.clone()))
    }
}

fn main() {
    application().run(|cx: &mut App| {
        bind_default_keybindings(cx);

        let bounds = Bounds::centered(None, size(px(920.0), px(720.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| DemoApp::new(window, cx)),
        )
        .detach();

        cx.activate(true);
    });
}
