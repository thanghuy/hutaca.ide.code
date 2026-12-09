# Kiến trúc

```
crates/
  rpc     khung Content-Length + JSON, luồng đọc nền (dùng chung cho LSP và DAP)
  text    bộ đệm văn bản (piece table) và TextModel (nhóm edit, undo/redo) theo đúng hành vi của VS Code, chưa có crate nào dùng (giai đoạn 1 của PLAN-vscode-rust)
  core    không có UI, không có tiến trình: ngôn ngữ, tô màu, tìm hàm gọi, cấu hình, workspace, Problems, tìm kiếm, git
  lsp     client Language Server: tìm server, đồng bộ tài liệu, call hierarchy, definition, diagnostics
  dap     client Debug Adapter: netcoredbg (stdio), js-debug (TCP), phiên debug với bắt tay và phiên con
  runner  chạy lệnh của cấu hình, stream output, dừng cả cây tiến trình
  app     giao diện egui (binary `hutaca`)
```

Trong `app`: `theme.rs` (token), `icons.rs` (Codicons), `widgets.rs` (component) là design system, mô tả ở [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md); `ui.rs`, `editor.rs`, `termview.rs` chỉ dùng chúng; `gallery.rs` là trang `--design-system`.

## Luồng

- **UI một luồng.** `HutacaApp` giữ mọi trạng thái; `ui.rs` vẽ và trả về danh sách `Action`; `app.rs` áp dụng chúng. Nhờ vậy test có thể điều khiển app bằng `Action` mà không cần cửa sổ.
- **Việc nặng ở luồng nền** (quét workspace, tìm kiếm, git, khởi động LSP, gọi DAP): gửi kết quả qua kênh `crossbeam` rồi gọi `waker` để egui vẽ lại. `poll()` đầu mỗi khung hình nhận hết kết quả.
- **Run:** `runner::spawn` → `RunEvent::Line/Exited` → tab Output; dòng nào khớp mẫu lỗi MSBuild/tsc thì vào Problems.
- **Ctrl+F12:** `find_symbol` hỏi LSP trước (đồng bộ file đang sửa, `prepareCallHierarchy` + `incomingCalls`, có thời hạn); lỗi, hết giờ hoặc không có server thì `core::callers::find_callers` quét song song mọi file cùng họ ngôn ngữ bằng bộ tách token của phần tô màu.
- **Debug:** `DebugSession::start` khởi động adapter, chạy vòng `select!` trên sự kiện và câu trả lời launch, phát `SessionEvent` cho UI. Khi dừng, UI lấy threads → stackTrace → scopes → variables ở luồng nền.

## Quyết định

- **egui** thay vì webview: một file chạy nhỏ, không cần Node/Chromium cho chính IDE, khởi động nhanh.
- **Không tự viết parser cho C#/TS:** LSP lo độ chính xác; phần tìm văn bản là dự phòng nhanh, đủ tốt cho code ứng dụng thường gặp.
- **DAP chứ không gọi trực tiếp debugger:** cùng một client cho .NET và trình duyệt, đổi adapter là xong.
- **Cấu hình TOML** đọc được và sửa tay được; không có thì tự nhận từ file dự án.
- **Icon là font (Codicons)** chứ không vẽ bằng hình hay nhúng SVG: một bộ thống nhất trên lưới 16px mà người dùng IDE đã quen, sắc nét mọi tỉ lệ, tô màu như chữ, không thêm thư viện render SVG.
- **Port từ VS Code thì lấy chính VS Code làm đáp án**: `tools/vscode-oracle` chạy mã nguồn VS Code (bản ghim trong `VSCODE_COMMIT`) để sinh fixture; test Rust phát lại và so sánh, không cần Node. `crates/text` giữ mô hình piece table của VS Code nhưng cân bằng bằng treap (tổng của cả cây con ở mỗi nút) thay cho cây đỏ-đen chỉ biết cây con bên trái: ít trường hợp hơn, hành vi như nhau. Undo/redo áp lại đúng văn bản đã ghi (VS Code áp lại qua bước chuẩn hoá xuống dòng, nên với file nhiều kiểu xuống dòng thì undo không trả về y nguyên); đổi EOL luôn là một bước undo riêng. Cursor và lệnh soạn thảo (`crates/text/src/cursor`) đi theo `cursor.ts` / `cursorTypeEditOperations.ts` tới từng chi tiết lạ (sắp xếp của V8 với bộ so sánh không nhất quán khi cắt, `substring` đổi chỗ tham số), vì test so từng bước với editor thật; regex trong `language-configuration.json` là regex JavaScript, được viết lại cho `fancy-regex` (`cursor/jsregex.rs`) thay vì nhúng một engine JS. Decoration (`crates/text/src/decorations.rs`) cũng dùng treap thay cây đỏ-đen của `intervalTree.ts`: sắp theo điểm đầu, mỗi nút giữ điểm cuối lớn nhất của cây con và một độ dời chưa đẩy xuống con, nên một edit dời mọi decoration phía sau bằng một lần tách/ghép. Offset là byte UTF-8 nên không trỏ được vào giữa cặp surrogate như VS Code đôi khi để lại sau một lần thay thế; Hutaca làm tròn xuống, như `validatePosition` của VS Code. Từ M6, `Document` của app giữ `hutaca_text::Editor`; văn bản dạng `String` chỉ được dựng lại khi có ai hỏi (`Document::text`, giữ tới edit sau). Breakpoint và Problems vẫn đi theo edit qua `crates/core/src/follow.rs`: văn bản trước/sau được tách thành các thay đổi rồi cho chạy qua một cây decoration; tô màu vẫn tokenize cả file sau mỗi edit (làm tăng dần theo dòng là việc sau). Sau một thay đổi khắp file (format, file đổi trên đĩa), breakpoint đi qua diff của VS Code (`crates/text/src/diff`, `follow::LineMap`): mỗi dòng tới chỗ ký tự đầu tiên của nó tới. Diff giữ nội bộ dòng UTF-16 đánh số từ 1 như VS Code, để các heuristic (điểm ranh giới, độ dài khối, thời hạn) cho đúng kết quả như VS Code, rồi mới đổi sang dòng từ 0 và cột byte ở API. Tìm kiếm (`crates/text/src/search.rs`) chạy regex qua `JsRegex` với cờ `u` như khung Find của VS Code.
