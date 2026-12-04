# Kiến trúc

```
crates/
  rpc     khung Content-Length + JSON, luồng đọc nền (dùng chung cho LSP và DAP)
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
