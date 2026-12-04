# Kế hoạch: các tính năng cơ bản còn thiếu của một IDE

Nhánh `claude/wizardly-dijkstra-u2vdix`, tách từ `main` (v0.1.2).

## 1. Hiện trạng

Hutaca đã mạnh ở phần **chạy / debug / Ctrl+F12** (xem [TASKS.md](TASKS.md)). Phần "IDE cơ bản" thì
cố ý tối giản vì "AI viết code". Đọc code (`crates/app/src/editor.rs`, `app.rs`, `ui.rs`,
`crates/core/src/workspace.rs`) và mã nguồn egui 0.38 thì thấy những chỗ thiếu sau, trong đó có
**hai lỗi gây mất dữ liệu**:

| # | Thiếu / lỗi | Ảnh hưởng | Bằng chứng |
|---|---|---|---|
| A | **File mở trong tab bị sửa bên ngoài (AI agent, `git checkout`, formatter) không được nạp lại.** Ctrl+S sau đó ghi đè lặng lẽ thay đổi của AI. | Mất dữ liệu — đúng trường hợp dùng chính của Hutaca | `on_focus_change` chỉ `rescan()` danh sách file; `Document` không nhớ trạng thái trên đĩa |
| B | **Tab khi đang chọn nhiều dòng xoá vùng chọn** rồi chèn `\t`; Shift+Tab chỉ lùi một dòng; Tab luôn chèn `\t` kể cả file dùng 4 dấu cách; Enter không giữ thụt lề | Mất code / code lệch thụt lề | `egui/src/widgets/text_edit/builder.rs` (nhánh `Key::Tab`, `TODO(emilk): auto-indent`) |
| C | Không có **Thay thế** trong file (Ctrl+H) | Thiếu tính năng cơ bản | TASKS mục 3 `[ ] Thay thế trong file` |
| D | Explorer chỉ đọc: không **tạo file/thư mục, đổi tên, xoá, copy đường dẫn** | Phải ra ngoài IDE | `tree_node` chỉ có click |
| E | Không có **Đi tới dòng** (Ctrl+G) | Thiếu | — |
| F | Lệnh dòng: **comment (Ctrl+/), chuyển dòng (Alt+↑/↓), nhân đôi (Shift+Alt+↑/↓), xoá dòng (Ctrl+Shift+K)** | Thiếu | — |
| G | Tab editor: không có **Lưu tất cả**, menu chuột phải (đóng tab khác / bên phải / đã lưu, copy đường dẫn, hiện trong Explorer) | Thiếu | `tabs()` chỉ có click / middle-click |

## 2. Phạm vi nhánh này

Theo thứ tự ưu tiên: A → B → C → D → E/F → G. Ngoài phạm vi (để sau): gợi ý code / hover / rename
qua LSP, format, đa con trỏ, chia đôi editor, minimap, diff/commit git, cây gọi nhiều tầng.

## 3. Thiết kế

Giữ nguyên kiến trúc hiện có: logic thuần (không UI) trong `hutaca-core` có test đơn vị; `ui.rs` chỉ
vẽ và đẩy `Action`; `app.rs` áp dụng `Action` (test điều khiển app không cần cửa sổ).

### A. Đồng bộ với đĩa — `editor.rs`, `app.rs`
- `Document` nhớ `disk: Option<DiskStamp>` (mtime, kích thước, hash nội dung) lúc mở / lưu / nạp lại.
- `poll()` mỗi ~1,5 s khi cửa sổ đang focus, và ngay khi focus quay lại: `stat` các file đang mở
  (rẻ: chỉ vài file); mtime/kích thước đổi thì đọc và so hash.
  - Tab **chưa sửa** → nạp lại lặng lẽ, giữ con trỏ, breakpoint đi theo dòng (`shift_lines`),
    báo LSP (`didChange`).
  - Tab **đang sửa** → `conflict = Changed`: thanh cảnh báo trên editor *"File đã đổi trên đĩa"*
    với **Nạp lại** / **Ghi đè**. Ctrl+S khi đang xung đột không ghi, chỉ nhắc chọn.
  - File **bị xoá** → `conflict = Deleted`: cảnh báo; Ctrl+S tạo lại file.

### B + F. Lệnh soạn thảo — `core/src/edit.rs` (mới)
Hàm thuần trên `(text, selection theo chỉ số ký tự)` → `Option<(text mới, selection mới)>`:
`indent`, `outdent`, `newline` (giữ thụt lề, thêm một mức sau `{ ( [`, tách `{|}` thành 3 dòng),
`toggle_comment`, `move_lines`, `duplicate_lines`, `delete_lines`, `detect_indent` (tab hay N
dấu cách, đoán từ file). `Language::line_comment()` cho biết `//`, `#`, `--`.
`editor::show` lấy (consume) các phím này **trước** khi `TextEdit` thấy chúng, chỉ khi editor đang
focus, áp dụng lệnh, đặt lại con trỏ trong `TextEditState`. Undo (Ctrl+Z) của egui vẫn chạy vì
egui ghi trạng thái văn bản mỗi khung hình.

### C. Thay thế — `core/src/text.rs`, find bar
`replace_ranges(text, ranges, with)`. Ctrl+H mở find bar kèm dòng *Thay bằng*: **Thay** (kết quả
hiện tại rồi sang kết quả sau), **Thay tất cả** (một lần sửa, một bước undo). Breakpoint đi theo dòng.

### D. Thao tác file — `core/src/workspace.rs`, Explorer
`validate_name`, `create_file`, `create_dir`, `rename`, `delete` (không cho tên rỗng, `..`, dấu `/`
`\`, trùng tên; không ra ngoài workspace). Menu chuột phải trên cây (và vùng trống):
*File mới, Thư mục mới, Đổi tên, Xoá, Copy đường dẫn, Copy đường dẫn tương đối*. Nhập tên qua
popup; xoá có hỏi lại (xoá hẳn, nói rõ trong hộp thoại). Tab đang mở đi theo khi đổi tên (cả
breakpoint), bị đóng khi xoá. Quét lại workspace + git sau mỗi thao tác.

### E. Đi tới dòng — popup Ctrl+G nhận `dòng` hoặc `dòng:cột`.

### G. Tab — Ctrl+Alt+S lưu tất cả; menu chuột phải tab: Đóng, Đóng tab khác, Đóng tab bên phải,
Đóng tab đã lưu, Copy đường dẫn, Hiện trong Explorer. Đóng hàng loạt bỏ qua tab chưa lưu và báo lại.

## 4. Kiểm tra
- Test đơn vị cho mọi hàm trong `edit.rs`, `replace_ranges`, thao tác file trong thư mục tạm.
- Test app (không cửa sổ): nạp lại khi file đổi trên đĩa / xung đột khi đang sửa / không ghi đè;
  thay thế + breakpoint; tạo / đổi tên / xoá file với tab đang mở; đi tới dòng; đóng tab khác.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Chạy app thật trên Xvfb và chụp màn hình các màn hình mới.

## 5. Kết quả

Đã làm đủ A–G. `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` sạch;
`cargo test --workspace` xanh (core 41, app 26, cộng các crate khác). Chạy app thật trên Xvfb và thử
bằng xdotool: tạo `Services/Hello.cs` từ menu chuột phải, gõ với Enter tự thụt lề, Shift+Alt+↓,
Ctrl+/, Ctrl+S; sửa file từ ngoài khi tab đang sửa → cảnh báo, file trên đĩa giữ nguyên, *Ghi đè*
ghi bản của người dùng; Ctrl+G `18:20`; Ctrl+H + *Thay tất cả* ("Đã thay 8 chỗ"); menu tab; đổi tên
và xoá thư mục.

Lỗi tìm thấy khi chạy thật và đã sửa:
- Popup nhập tên không giữ được bàn phím khi mở từ menu chuột phải → giữ focus mỗi khung hình, Enter đọc trực tiếp.
- Editor xin focus đúng khung hình hộp thoại vừa đóng nên không nhận phím (sau *File mới*, *Đi tới dòng*) → xin lại tối đa 3 khung hình.
- Nhiều phím trong một khung hình (giữ Alt+↓ khi máy chậm) chỉ chạy một lệnh → chạy hết, theo đúng thứ tự.
- Ô tìm điền sẵn từ dưới con trỏ mà không bôi chọn, gõ bị nối vào → bôi chọn sẵn.

Còn lại (ghi trong TASKS.md): Tab trong ô Tìm chưa nhảy sang ô Thay bằng (egui đi theo thứ tự widget).
Phát hiện bên lề (có từ trước): Esc khi đang mở find bar đóng find bar thay vì menu chuột phải đang mở.
