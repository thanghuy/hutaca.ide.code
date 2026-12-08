# Kế hoạch: format code chuẩn cho JS/TS/C# và thêm phím tắt

Tiếp nối [PLAN-ide-basics.md](PLAN-ide-basics.md), cùng nhánh.

## 1. Hiện trạng

- **Chưa có format.** Không lệnh, không phím, không đọc `.editorconfig` / `.prettierrc`. Client LSP
  (`crates/lsp`) chưa khai báo hay gọi `textDocument/formatting`.
- **Breakpoint sẽ dồn về một dòng khi format.** `text::shift_lines` chỉ so phần đầu/cuối giống nhau;
  format sửa rải rác khắp file nên cả vùng giữa coi như "đã đổi" và mọi breakpoint trong đó dồn
  về dòng đầu vùng. Nạp lại file do AI sửa (vừa làm) cũng bị y như vậy.
- **Phím tắt:** đã có ~25 phím, nhưng thiếu nhiều phím chuẩn VS Code mà người dùng quen tay
  (Shift+Alt+F, Ctrl+Shift+P, Ctrl+B, Ctrl+J, Ctrl+Tab, Ctrl+Enter…). Không có chỗ nào để *tra*
  phím tắt; chú thích phím vẫn ghi `Ctrl` trên macOS (TASKS mục 2).

## 2. Thế nào là "chuẩn"

| Ngôn ngữ | Chuẩn của hệ sinh thái | Cấu hình |
|---|---|---|
| JS/TS (cả JSON, CSS/SCSS, HTML, Markdown, YAML) | **Prettier**: gần như mọi dự án Angular/React dùng | `.prettierrc*` / `package.json#prettier`, và `.editorconfig` |
| C# | **`.editorconfig` + bộ format Roslyn**: `dotnet format` (có sẵn trong .NET SDK 6+), cũng là bộ format của csharp-ls/OmniSharp. **CSharpier** khi dự án đã chọn nó | `.editorconfig`; `.csharpierrc*` |

Hutaca **không tự viết bộ format**: gọi đúng công cụ của dự án để kết quả trùng với CI và với máy
đồng nghiệp.

## 3. Thiết kế

### 3.1 Chọn công cụ format — `core/src/format.rs` (thuần, có test)
Theo thứ tự, công cụ đầu tiên có thì dùng:
- **Web:** Prettier của workspace (`node_modules/.bin/prettier`, tìm từ thư mục file lên gốc) →
  Prettier trên PATH → language server (`textDocument/formatting`).
- **C#:** CSharpier nếu dự án đã chọn (`.config/dotnet-tools.json` có `csharpier`, hoặc có
  `.csharpierrc*`) → language server (Roslyn, theo `.editorconfig`) → `dotnet format whitespace`.
- `.hutaca/settings.toml` ghi đè được: `[format] on_save = true`, `web = "prettier" | "lsp" | "off"`,
  `csharp = "csharpier" | "dotnet" | "lsp" | "off"` (mặc định `"auto"`).

### 3.2 Chạy công cụ — `runner/src/format.rs`
- Văn bản trong tab (kể cả chưa lưu) đi qua **stdin → stdout**, có thời hạn (10 s; `dotnet format`
  30 s), ở luồng nền: UI không đứng.
  - `prettier --stdin-filepath <file>`: Prettier tự tìm config theo đường dẫn.
  - CSharpier: `csharpier format --write-stdout` (≥ 1.0), cũ hơn `dotnet-csharpier --write-stdout`.
  - `dotnet format` không đọc stdin: chép văn bản vào thư mục tạm, kèm `.editorconfig` gộp từ thư mục
    của file lên gốc, chạy `dotnet format whitespace <tmp> --folder`, đọc lại.
- Lỗi cú pháp / thiếu công cụ → toast nói rõ lý do và cách cài, văn bản giữ nguyên.

### 3.3 Language server — `lsp/src/lib.rs`
Khai báo `formatting` trong capabilities; `supports_formatting()`; `format(path, text, tab, spaces)`
gửi `textDocument/formatting`, áp `TextEdit[]` từ cuối lên đầu (đổi vị trí UTF-16/UTF-8 đúng).

### 3.4 Áp kết quả — `app.rs`
- Một lần sửa (một Ctrl+Z). Bỏ qua nếu người dùng gõ thêm trong lúc chờ (revision khác).
- **Breakpoint và con trỏ đi theo dòng** nhờ `text::map_lines` mới: diff theo dòng (bỏ qua khác biệt
  khoảng trắng) bằng crate `similar`; dùng cho format và cho nạp lại từ đĩa. (Từ M5 của
  `PLAN-vscode-rust.md`: `follow::LineMap`, dùng diff của VS Code port sang Rust.)
- **Format khi lưu** (`on_save`): Ctrl+S → format → lưu. Lưu tất cả cũng vậy.

### 3.5 Cấu hình chuẩn — lệnh "Tạo cấu hình format chuẩn"
Ghi các file **còn thiếu** (không ghi đè file có sẵn) vào gốc workspace:
- `.editorconfig`: UTF-8, xuống dòng cuối file, bỏ khoảng trắng cuối dòng; 2 dấu cách cho web,
  4 cho C#; các luật format C# theo mặc định .NET (ngoặc Allman, thụt `case`, khoảng trắng quanh
  toán tử…), `using` System trước, file-scoped namespace, `_camelCase` cho field private (mức gợi ý).
- `.prettierrc.json`: `printWidth 100`, `singleQuote` (quy ước Angular/React phổ biến); có
  `angular.json` thì HTML dùng parser `angular`.
- `.hutaca/settings.toml` mẫu (format khi lưu: tắt).

### 3.6 Phím tắt (theo VS Code; macOS thay Ctrl bằng ⌘)
| Phím | Việc |
|---|---|
| Shift+Alt+F (Linux thêm Ctrl+Shift+I) | Format file |
| Ctrl+Shift+P, F1 | **Bảng lệnh**: mọi lệnh kèm phím tắt, gõ để lọc. Cũng là chỗ tra phím tắt |
| Ctrl+B / Ctrl+J | Ẩn/hiện khung bên / khung dưới |
| Ctrl+Shift+E / D / G | Explorer / Run & Debug / Git |
| Ctrl+Tab, Ctrl+PageDown / Ctrl+Shift+Tab, Ctrl+PageUp | Tab sau / trước |
| Ctrl+Enter / Ctrl+Shift+Enter | Chèn dòng dưới / trên |
| Ctrl+L | Chọn dòng |
| Ctrl+] / Ctrl+[ | Thụt lề / bớt thụt lề |

Bảng lệnh liệt kê cả lệnh không có phím: *Bật/tắt format khi lưu*, *Tạo cấu hình format chuẩn*,
*Mở .hutaca/settings.toml*.

## 4. Kiểm tra
- Test đơn vị: chọn công cụ (`format.rs`), `map_lines`, sinh cấu hình, đọc settings; LSP formatting
  với server giả; các lệnh dòng mới.
- Test với công cụ thật (tự bỏ qua khi máy không có): Prettier, `dotnet format`, CSharpier.
- Test app: format giữ breakpoint, format khi lưu, bỏ kết quả khi đã gõ thêm.
- Chạy app thật trên Xvfb: Shift+Alt+F trên file TS và C#, bảng lệnh.

## 5. Kết quả

Đã làm đủ mục 3. `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` sạch;
`cargo test --workspace` xanh (core 48, app 30, runner 6, lsp 5 + 2 với server thật, cộng các crate
khác). Test app dùng một "prettier" giả trong `node_modules/.bin` nên không phụ thuộc máy; runner có
test với Prettier và `dotnet format` thật.

Chạy app thật trên Xvfb (xdotool):
- C# (`OrdersController.cs`, làm lệch thụt lề và khoảng trắng): Shift+Alt+F → *Đã format bằng dotnet
  format*, Allman giữ nguyên, breakpoint dòng 25 vẫn ở dòng 25.
- Bảng lệnh: gõ "format chuan" → *Tạo cấu hình format chuẩn* → tạo `.editorconfig`,
  `.prettierrc.json`, `.hutaca/settings.toml`.
- TS (`orders.component.ts`): Shift+Alt+F → Prettier theo `.prettierrc.json` vừa tạo (giữ nháy đơn,
  thêm `;`); bật format khi lưu bằng nút `{ }`, Ctrl+Enter, gõ `this.total=0`, Ctrl+S → file trên đĩa
  là `this.total = 0;`. Ctrl+B, Ctrl+J, Ctrl+L, Ctrl+], Ctrl+[ chạy đúng.

Lỗi tìm thấy khi chạy thật và đã sửa:
- Trên X11, Shift+Alt+F còn gửi chữ "F" vào editor (`QueryFAsync`); Alt+Shift+H (có từ trước) cũng vậy →
  bỏ chữ gõ trong khung hình có phím tắt Alt.
- Bấm lề trái ở dòng 25 đặt breakpoint ở dòng 24 (có từ trước): khoảng cách dòng của galley không đúng
  bằng chiều cao dòng của font, sai số cộng dồn → tính dòng theo vị trí thật của galley (cả vùng dòng
  đang thấy để vẽ số dòng).
- Con trỏ giữ cột cũ khi thụt lề của dòng đổi → cột tính lại theo thụt lề mới.
- Gõ không dấu trong bảng lệnh không ra lệnh tiếng Việt → bỏ dấu cả hai phía khi lọc.

Chưa kiểm tra được: CSharpier thật (không cài được trong môi trường build), format qua language server
C# thật (máy không có csharp-ls); đường LSP có test với server giả.
