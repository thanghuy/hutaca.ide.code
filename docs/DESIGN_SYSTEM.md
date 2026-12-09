# Design system

Hutaca vẽ toàn bộ giao diện bằng egui, nên design system nằm ngay trong code, ở bốn file của `crates/app/src/`:

| File | Nội dung |
|---|---|
| `theme.rs` | **Token**: màu, khoảng cách, bo góc, kích thước, cỡ chữ, đổ bóng, màu cú pháp, màu terminal; dựng `egui::Style` từ chúng |
| `icons.rs` | **Bộ icon**: Codicons (font icon của VS Code), enum `Icon` theo ý nghĩa |
| `widgets.rs` | **Component** dùng chung: nút, dropdown, toolbar, dòng danh sách, thẻ, tab khung, status bar, badge, phím tắt, icon file, empty state |
| `gallery.rs` | Trang **catalogue sống**: `hutaca --design-system` vẽ mọi token, icon, component bằng chính code của app |

![Design system: icon](design-system-icons.png)

Mở catalogue:

```bash
cargo run -p hutaca-ide -- --design-system
```

## Nguyên tắc

1. **Không số cứng trong view.** `ui.rs`, `editor.rs`, `termview.rs` chỉ dùng token (`theme::space::MD`, `theme::radius::BASE`, `theme::size::HEADER`…). Cần một giá trị mới thì thêm token, đừng viết `8.0`.
2. **Màu theo ý nghĩa, không theo sắc.** View dùng `TEXT_WEAK`, `DANGER`, `ACTION_RUN`, không dùng `palette::GRAY_12` hay `RED_500`. Đổi bảng màu chỉ sửa `theme.rs`.
3. **Một hành động, một icon, một màu — ở mọi nơi.** Run luôn là `Icon::Run` màu `ACTION_RUN` (xanh lá), Debug là `Icon::Debug` màu accent, Stop đỏ, các bước debug xanh dương. Thanh tiêu đề, thẻ cấu hình, status bar, Output đều giống nhau.
4. **Đọc được.** Chữ đạt WCAG 2.1 AA (≥ 4.5:1) trên mọi nền chứa chữ; test `theme::tests::text_tokens_meet_wcag_aa` chặn CI nếu một token tụt dưới ngưỡng.
5. **Ít lớp, ít viền.** Chiều sâu thể hiện bằng nền sáng dần (thanh tiêu đề → panel → editor → thẻ), viền 1px chỉ để tách vùng.

## 1. Màu

Ba lớp: **palette** (giá trị thô, chỉ `theme.rs` dùng) → **token ngữ nghĩa** (view dùng) → component.

### Bề mặt

| Token | Giá trị | Dùng cho |
|---|---|---|
| `BG_INPUT` | `#121317` | Ô nhập (giếng tối hơn nền chứa nó) |
| `BG_TITLE`, `BG_ACTIVITY`, `BG_STATUS` | `#141519` | Thanh tiêu đề, thanh hoạt động, status bar |
| `BG_PANEL` | `#191b20` | Khung bên, dải tab |
| `BG_EDITOR` | `#1c1e23` | Editor, khung dưới |
| `BG_CARD` | `#22252b` | Thẻ, menu, hộp thoại, toast |
| `BG_HOVER` / `BG_CARD_HOVER` | `#262930` / `#282b32` | Dưới con trỏ |
| `BG_ACTIVE` | `#2e323a` | Đang nhấn, dòng được chọn |
| `BORDER` / `BORDER_STRONG` | `#2a2d34` / `#3a3e47` | Viền vùng / viền nổi (menu, hover) |

### Chữ

| Token | Giá trị | Tương phản trên `BG_EDITOR` | Dùng cho |
|---|---|---|---|
| `TEXT` | `#d8dbe1` | 12.0:1 | Tên, code, giá trị |
| `TEXT_WEAK` | `#9399a5` | 5.8:1 | Nhãn, icon khi nghỉ |
| `TEXT_FAINT` | `#818793` | 4.6:1 | Chú thích, đường dẫn, số dòng, gợi ý |
| `TEXT_DISABLED` | `#555b66` | 2.4:1 | **Chỉ** control bị tắt (WCAG cho phép) |
| `ON_ACCENT` | `#1a1008` | 6.5:1 trên accent | Chữ/icon trên nền cam (chữ trắng chỉ 2.9:1) |

### Accent và trạng thái

| Token | Giá trị | Dùng cho |
|---|---|---|
| `ACCENT` | `#f0742b` | Thương hiệu: tab đang mở, thẻ được chọn, focus, nút chính, status bar khi debug |
| `ACCENT_HOVER` / `ACCENT_PRESSED` | `#f48848` / `#d9631e` | Trạng thái của nút chính |
| `ACCENT_SUBTLE` | accent 8% | Nền thẻ được chọn |
| `SELECTION` | accent 33% | Vùng chọn chữ (editor, terminal) |
| `SUCCESS` = `ACTION_RUN` | `#3fc15c` | Run, đang chạy, đã cài |
| `DANGER` = `ACTION_STOP` | `#ee5d55` | Stop, lỗi, breakpoint |
| `WARNING` | `#e2b340` | Cảnh báo, dòng đang dừng, thiếu công cụ |
| `INFO` = `ACTION_STEP` | `#61afef` | Thông tin, các bước debug, liên kết |
| `DANGER_TEXT` | `#f08a84` | Dòng stderr trong Output (đỏ nhưng dễ đọc khi dài) |
| `LANG_CSHARP` / `LANG_WEB` / `LANG_DATA` / `LANG_OTHER` | tím / xanh / vàng / xám | Icon file theo họ ngôn ngữ |

Màu cú pháp ở `theme::syntax`, 16 màu terminal ở `theme::ANSI` (khớp màu editor).

## 2. Chữ

Inter (giao diện) và JetBrains Mono (code), nhúng sẵn, đủ dấu tiếng Việt.

| Token | Cỡ | Kiểu | Dùng cho |
|---|---|---|---|
| `FS_DISPLAY` | 26 | Inter SemiBold | Màn hình chào |
| `FS_TITLE` | 15 | Inter SemiBold | Tiêu đề hộp thoại |
| `FS_LARGE` | 14 | Inter SemiBold | Tên nhánh, tiêu đề popup, ô Quick open |
| `FS_UI` | 13 | Inter | Chữ mặc định |
| `FS_SMALL` | 12 | Inter | Chi tiết, status bar, breadcrumb |
| `FS_CAPS` | 11 | Inter, viết hoa, giãn 0.7 | Tiêu đề mục (`theme::caps`), tab khung dưới |
| `CODE_SIZE` | 14 | JetBrains Mono | Editor |
| `TERM_SIZE` | 13.5 | JetBrains Mono | Terminal |
| `FS_MONO_UI` | 12.5 | JetBrains Mono | Lệnh, biến, đoạn code trong danh sách |

## 3. Khoảng cách, bo góc, kích thước, đổ bóng

**`theme::space`** — lưới 4 điểm: `XXS 2 · XS 4 · SM 6 · MD 8 · LG 12 · XL 16 · XXL 24 · XXXL 32`.

**`theme::radius`** — **một bán kính: 8px** cho mọi thứ (nút, ô nhập, dòng danh sách, tab terminal, thẻ, toast, hộp thoại). Có ba giá trị suy ra để các đường cong vẫn cùng một họ:

| Token | Giá trị | Dùng khi | Lý do |
|---|---|---|---|
| `BASE` | 8 | Mọi hình cao từ 24px | Số gốc |
| `SMALL` | 6 | Hình thấp hơn 24px: phím tắt, nút × trên tab, mục status bar, nút icon 18–22px | Bo 8 trên khối 18px gần thành viên thuốc; 6 giữ đúng tỉ lệ bo/chiều cao của 8 trên nút 26px |
| `RING` | 10 = 8 + 2 | Viền focus cách hình 2px | Đồng tâm với góc 8 bên trong |
| `WRAP` | 12 = 8 + 4 | Khung ôm sát các nút 8px với khe `space::XS`: thanh Run/Debug, menu | Đồng tâm: góc ngoài = góc trong + khe |
| `FULL` | viên thuốc | Badge đếm, thanh chọn | |

`radius::fit(h)` chọn giữa `SMALL` và `BASE` theo chiều cao, dùng cho widget có nhiều cỡ (nút icon). Hình chạm mép vùng (tab editor, thanh tiêu đề, khung bên) để vuông.

**`theme::size`** — chiều cao control: `CONTROL_XS 18` (× trong tab/dòng) · `CONTROL_SM 22` (nút trên header) · `CONTROL_MD 26` (mặc định, toolbar Run) · `CONTROL_LG 32` (nút hộp thoại lớn) · `CONTROL_XL 36` (thanh hoạt động). Vùng cửa sổ: `TITLEBAR 46` · `ACTIVITY_BAR 48` · `HEADER 36` (mọi hàng tiêu đề: tab editor, tiêu đề khung bên, tab khung dưới) · `STATUS_BAR 24` · `TREE_INDENT 14`.

**`theme::elevation`** — `POPUP` (menu, toast: lệch 6, mờ 18) và `DIALOG` (hộp thoại: lệch 10, mờ 30).

## 4. Icon

Bộ icon là **[Codicons](https://github.com/microsoft/vscode-codicons)** — font icon chính thức của VS Code (bản `@vscode/codicons` 0.0.46-24, CC BY 4.0, ghi công ở `crates/app/assets/icons/LICENSE.md`). Lý do chọn:

- **Chuẩn của IDE**: người dùng đã quen từng glyph (Step over, Step into, Breakpoint…) từ VS Code; không phải đoán.
- **Một bộ, một nét vẽ**: mọi glyph vẽ trên cùng lưới 16px, cùng độ dày nét — khác bộ icon tự vẽ trước đây (mỗi icon một tỉ lệ, nét dày theo kích thước).
- **Sắc nét**: font vector, hiển thị ở 16px đúng lưới pixel (tắt hinting và subpixel binning cho riêng font này, đặt glyph vào đúng pixel vật lý).
- **Nhẹ**: một file 150 KB nhúng vào binary, tô màu như chữ.

### Quy tắc dùng

- Gọi icon **theo ý nghĩa**: `Icon::Run`, `Icon::StepOver` — không viết codepoint. Cần glyph mới thì thêm một biến thể vào `enum Icon` (kèm tên codicon trong doc comment, trong `codepoint()`, `name()` và `GROUPS`). Test `every_icon_is_in_the_font` kiểm tra mọi codepoint có trong font.
- **Kích thước** (`theme::icon_size`): `MD 16` là lưới gốc và mặc định; `SM 14` trong dòng danh sách, status bar, tab; `LG 20`; `XL 24` cho thanh hoạt động và empty state. Nút icon tự chọn cỡ theo cỡ nút (`icon_size::for_button`).
- **Màu**: `TEXT_WEAK` khi nghỉ, `TEXT` khi hover/được chọn, `TEXT_DISABLED` khi tắt; hành động và trạng thái giữ màu riêng (`ACTION_RUN`, `DANGER`, `WARNING`…).
- **Icon file**: chữ viết tắt ngôn ngữ (`C#`, `TS`, `{}`) tô theo họ ngôn ngữ, hoặc glyph `file`/`markdown`/`list-flat` (`widgets::file_icon`). Thư mục: `folder` / `folder-opened`.

### Danh mục (79 icon)

**Workbench**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `Files` | `files` | `EAF0` | Explorer view |
| `Search` | `search` | `EA6D` | Search view, search fields |
| `RunDebug` | `debug-alt` | `EB91` | Run and Debug view |
| `SourceControl` | `source-control` | `EA68` | Git view |
| `Settings` | `settings-gear` | `EB51` | Settings, edit configuration |
| `Terminal` | `terminal` | `EA85` | Terminal |
| `Output` | `output` | `EB9D` | Output tab |
| `Problems` | `warning` | `EA6C` | Problems tab (same glyph as Warning) |
| `LayoutSidebar` | `layout-sidebar-left` | `EBF3` | Toggle the side bar |
| `LayoutPanel` | `layout-panel` | `EBF2` | Toggle the bottom panel |

**Run & debug**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `Run` | `run` | `EB2C` | Run a configuration (green) |
| `RunAll` | `run-all` | `EB9E` | Several configurations at once (compound) |
| `Debug` | `debug-alt-small` | `EBA8` | Start debugging (accent) |
| `Stop` | `debug-stop` | `EAD7` | Stop (red) |
| `Pause` | `debug-pause` | `EAD1` | Pause the debuggee |
| `Continue` | `debug-continue` | `EACF` | Continue (F5) |
| `StepOver` | `debug-step-over` | `EAD6` | Step over (F10) |
| `StepInto` | `debug-step-into` | `EAD4` | Step into (F11) |
| `StepOut` | `debug-step-out` | `EAD5` | Step out (Shift+F11) |
| `Restart` | `debug-restart` | `EAD2` | Restart |
| `Breakpoint` | `debug-breakpoint` | `EA71` | Breakpoint (red) |
| `BreakpointUnverified` | `debug-breakpoint-unverified` | `EABC` | Breakpoint the debugger has not bound |
| `StackFrame` | `debug-stackframe` | `EB8B` | Paused line, call stack frame |
| `StackFrameActive` | `debug-stackframe-active` | `EB89` | Selected call stack frame |
| `DebugConsole` | `debug-console` | `EB9B` | Debug console |
| `Bug` | `bug` | `EAAF` | Debug view của khung Run |
| `Beaker` | `beaker` | `EA79` | Test Explorer |

**Actions**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `Add` | `add` | `EA60` | New terminal, add |
| `Close` | `close` | `EA76` | Close a tab, dismiss |
| `Trash` | `trash` | `EA81` | Kill, delete |
| `ClearAll` | `clear-all` | `EABF` | Clear output |
| `Refresh` | `refresh` | `EB37` | Reload |
| `Edit` | `edit` | `EA73` | Edit |
| `Save` | `save` | `EB4B` | Save |
| `Copy` | `copy` | `EBCC` | Copy |
| `NewFile` | `new-file` | `EA7F` | New file |
| `NewFolder` | `new-folder` | `EA80` | New folder |
| `CollapseAll` | `collapse-all` | `EAC5` | Collapse all |
| `LinkExternal` | `link-external` | `EB14` | Open in browser |
| `More` | `ellipsis` | `EA7C` | More actions |
| `CaseSensitive` | `case-sensitive` | `EAB1` | Match case |
| `WholeWord` | `whole-word` | `EB7E` | Match whole word |
| `Regex` | `regex` | `EB38` | Regular expression |
| `Filter` | `filter` | `EAF1` | Filter |

**Navigation**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `ChevronDown` | `chevron-down` | `EAB4` | Open folder, menu, next |
| `ChevronUp` | `chevron-up` | `EAB7` | Previous |
| `ChevronRight` | `chevron-right` | `EAB6` | Closed folder, breadcrumb |
| `ChevronLeft` | `chevron-left` | `EAB5` | Back |
| `ArrowUp` | `arrow-up` | `EAA1` | Commits ahead |
| `ArrowDown` | `arrow-down` | `EA9A` | Commits behind |
| `GoToFile` | `go-to-file` | `EA94` | Quick open |
| `CallIncoming` | `call-incoming` | `EB92` | Show callers (Ctrl+F12) |
| `References` | `references` | `EB36` | Go to definition / references |

**Status**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `Error` | `error` | `EA87` | Errors (red) |
| `Warning` | `warning` | `EA6C` | Warnings (yellow) |
| `Info` | `info` | `EA74` | Information (blue) |
| `Pass` | `pass` | `EBA4` | Passed, installed (green) |
| `Check` | `check` | `EAB2` | Done, selected |
| `CircleFilled` | `circle-filled` | `EA71` | Running, unsaved (dot) |
| `CircleOutline` | `circle-outline` | `EABC` | Not available |
| `Loading` | `loading` | `EB19` | Working (spin it) |
| `Sync` | `sync` | `EA77` | Syncing |
| `GitBranch` | `git-branch` | `EC6F` | Current branch |
| `Lightbulb` | `lightbulb` | `EA61` | Hint |

**Files & symbols**

| `Icon::` | Codicon | U+ | Dùng cho |
|---|---|---|---|
| `Folder` | `folder` | `EA83` | Closed folder |
| `FolderOpened` | `folder-opened` | `EAF7` | Open folder |
| `File` | `file` | `EA7B` | Any file |
| `FileCode` | `file-code` | `EAE9` | Source file |
| `Json` | `json` | `EB0F` | JSON, config |
| `ListFlat` | `list-flat` | `EB84` | YAML, TOML: lines of settings |
| `Markdown` | `markdown` | `EB1D` | Markdown |
| `FileMedia` | `file-media` | `EAEA` | Image |
| `Database` | `database` | `EACE` | SQL |
| `Globe` | `globe` | `EB01` | Web project, URL |
| `Server` | `server-process` | `EBA2` | Backend project |
| `SymbolMethod` | `symbol-method` | `EA8C` | Method, function |
| `SymbolClass` | `symbol-class` | `EB5B` | Class |
| `SymbolVariable` | `symbol-variable` | `EA88` | Variable |
| `SymbolNamespace` | `symbol-namespace` | `EA8B` | Namespace, object |

## 5. Bố cục cửa sổ

```
┌ titlebar ───────────────────────────────────────────────────┐
│ act │ khung trái    │ editor              │ khung Run   │ act │
│ bar │ Explorer /    │                     │ Run / Debug │ bar │
│     │ Search / Git  ├─────────────────────┤ / Ports /   │     │
│     │               │ Output/Terminal/... │ Tests       │     │
└ status bar ─────────────────────────────────────────────────┘
```

- Mã nguồn bên trái, chạy và debug bên phải. Mỗi bên có thanh hoạt động riêng (`ACTIVITY_BAR`), vạch accent của mục đang chọn nằm ở mép cửa sổ.
- Thanh hoạt động bên phải chọn view của khung Run: Run, Debug, Ports, Test Explorer. Các panel là thẻ bo góc `BASE` (`theme::card`), cách nhau `space::SM`.
- Cả hai khung kéo được độ rộng.
- Cửa sổ hẹp hơn 1000px: khung Run khởi động thu gọn; Debug (F5) tự mở lại view Debug.

## 6. Component (`widgets.rs`)

![Design system: component](design-system-components.png)

| Component | Hàm | Quy cách |
|---|---|---|
| Nút chữ | `button(ui, text, icon, Variant, large)` | Cao `CONTROL_MD` (lớn: `CONTROL_LG`), bo `BASE`, đệm ngang `LG`, chữ SemiBold. `Primary` nền accent + chữ `ON_ACCENT` (một nút chính mỗi hộp thoại); `Secondary` nền thẻ + viền; `Ghost` trong suốt tới khi hover; `Danger` viền đỏ, hover nền đỏ (hành động phá huỷ: "Không lưu"). Tắt: nền thẻ, chữ `TEXT_DISABLED`. Focus: vòng accent bo `RING`. |
| Nút icon | `icons::button(ui, icon, color, size, tooltip)` | Vuông, không viền; hover `BG_HOVER`, nhấn `BG_ACTIVE`, bo `radius::fit(size)` (6 dưới 24px, còn lại 8); luôn có tooltip (kèm phím tắt). |
| Dropdown | `dropdown(...)` | Nút không viền: icon, nhãn, chi tiết mờ, chevron; dùng với `egui::Popup::menu`. |
| Menu | `menu_items(ui)`, `menu_caption(ui, text)` | Gọi đầu mỗi menu / context menu: mục có padding `space::MD`, chữ cách mép khung 12 (= `WRAP`); nhãn nhóm thẳng hàng với chữ của mục. |
| Toolbar | `toolbar(ui, ...)`, `toolbar_divider(ui)` | Dải nổi chứa nút icon (Run/Debug/Stop, thanh debug): nền panel, viền, bo `WRAP` ôm nút bo `BASE`. |
| Dòng danh sách | `list_row(ui, id, selected, ...)` | Toàn chiều rộng; hover/chọn đổi nền; bo `BASE`. Breakpoint, call stack, Problems, cây thư mục, Quick open. |
| Thanh chọn | `selection_bar(ui, rect)` | Vạch accent 2px bên trái mục đang chọn (thanh hoạt động, popup danh sách). |
| Thẻ | `card_frame(selected, hovered)` | Cấu hình chạy: nền thẻ, bo `BASE`; được chọn: viền accent + nền `ACCENT_SUBTLE`. |
| Tab khung | `panel_tab(ui, label, selected, count)` | Chữ hoa `FS_CAPS`, gạch chân accent 2px khi chọn, badge đếm; cả chiều cao header là vùng bấm. |
| Mục status bar | `status_item(ui, icon, text, fg, tooltip)` | Icon `SM` + chữ `FS_SMALL`; khi debug cả thanh đổi nền accent, chữ `ON_ACCENT`. |
| Chỉ báo | `status_dot`, `count_badge` | Chấm trạng thái 7px; badge số bo tròn hẳn. |
| Phím tắt | `kbd(ui, key)`, `shortcut(ui, "Ctrl+Shift+F")` | Nắp phím mono, bo `SMALL`, viền dưới đậm. |
| Icon file | `file_icon(ui, lang)`, `paint_file_icon`, `folder_icon` | Ô 16pt, xem mục Icon. |
| Bề mặt nổi | `floating_frame()` | Toast: nền thẻ, viền mạnh, bo `BASE`, bóng `POPUP`. Menu của egui bo `WRAP` (xem Menu). |
| Empty state | `empty_state(ui, icon, text, add)` | Icon `XL` màu `TEXT_DISABLED`, một dòng chữ mờ, một nút hành động. |
| Chữ | `section`, `hint`, `panel_title`, `mono`, `theme::caps`, `theme::strong` | Tiêu đề mục, gợi ý, tiêu đề khung, chữ mono. |

## Thêm hoặc đổi

- **Màu/khoảng cách mới**: thêm token vào `theme.rs` (có doc comment nói dùng cho gì), thêm vào `gallery.rs`, cập nhật bảng ở đây.
- **Icon mới**: thêm biến thể vào `Icon`, chạy `cargo test -p hutaca-ide icons`, xem trong `--design-system`.
- **Component mới**: chỉ khi một mẫu lặp lại ở ≥ 2 view; đặt trong `widgets.rs`, lấy mọi số từ token, thêm một mẫu vào `gallery.rs`.
- **Kiểm tra**: `cargo test -p hutaca-ide` (tương phản, lưới khoảng cách, icon trong font), rồi mở `--design-system` và app thật.
