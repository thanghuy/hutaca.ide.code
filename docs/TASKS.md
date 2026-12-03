# Danh sách việc

Mục tiêu: IDE Rust nhẹ, mượt, chỉ để **chạy và debug** web (Angular, React) và C#; **Ctrl+F12** cho biết hàm nào gọi hàm hiện tại; giao diện đơn giản như ảnh thiết kế; chạy trên macOS, Linux, Windows.

`[x]` đã xong và có test hoặc đã kiểm tra bằng ảnh chụp · `[~]` có code nhưng chưa kiểm tra được với công cụ thật · `[ ]` chưa làm.

## 1. Nền tảng

- [x] Workspace Cargo 6 crate: `rpc`, `core`, `lsp`, `dap`, `runner`, `app` (binary `hutaca`)
- [x] Build release nhỏ: LTO thin, strip, panic=abort; dependency build tối ưu ngay cả bản dev
- [x] Giao diện egui/eframe (vẽ bằng GPU, một luồng UI, công việc nặng chạy ở luồng nền rồi đánh thức UI)
- [x] Font kèm theo: Inter + JetBrains Mono (đủ dấu tiếng Việt, ligature `=>`), giấy phép OFL
- [x] Icon vẽ bằng code (không cần ảnh, không lỗi font)
- [x] Nhớ trạng thái: workspace, tab đang mở, breakpoint, cấu hình đang chọn, ngôn ngữ
- [x] Dòng lệnh: `hutaca [THƯ MỤC] [FILE[:DÒNG]]…`, `--version`, `--help`
- [x] CI: fmt, clippy, test trên Ubuntu, macOS, Windows; release theo tag `v*` (Linux, macOS x64/arm64, Windows)

## 2. Giao diện (theo ảnh thiết kế)

- [x] Thanh tiêu đề: logo, tên, menu workspace (đổi thư mục, đổi ngôn ngữ Việt/Anh)
- [x] Viên "▸ OneApi · .NET ⌄" chọn cấu hình + ▶ Run, ▷ Debug, ■ Stop
- [x] Thanh debug khi đang dừng: Continue, Step over/into/out, Stop
- [x] Thanh hoạt động: Explorer, Search, Run (thanh cam bên trái), Git
- [x] Khung RUN & DEBUG: thẻ cấu hình (viền cam khi chọn, ▶/▷ trên từng thẻ), BREAKPOINTS ("Click lề trái editor để đặt"), DEBUGGER (.NET → netcoredbg, Angular/React → js-debug, có/không có)
- [x] Tab editor có nhãn ngôn ngữ (C#, TS…), dấu ● khi chưa lưu, breadcrumb `backend › OneApi › Controllers › OrdersController.cs`
- [x] Khung dưới: Output / Terminal / Problems (đếm lỗi), dòng gợi ý "Bấm ▶ Run hoặc Debug (F5)…"
- [x] Màn hình chào khi chưa mở file / chưa mở thư mục
- [x] So sánh với ảnh thiết kế bằng ảnh chụp tự động (Xvfb + xdotool)

## 3. Editor (tối thiểu, vì AI viết code)

- [x] Mở/lưu (ghi file tạm rồi đổi tên, không mất dữ liệu), từ chối file nhị phân / quá 20 MB
- [x] Tô màu: C# (verbatim, interpolated, raw string), TS/JS (template, decorator), HTML, CSS, JSON, SQL, Markdown…
- [x] Lề trái: số dòng, chấm breakpoint, mũi tên dòng đang dừng; tô nền dòng hiện tại / dòng debug
- [x] Gạch chân lỗi (Problems), rê chuột xem nội dung
- [x] Menu chuột phải: Show callers, Go to definition
- [x] Hỏi trước khi đóng tab chưa lưu
- [x] Mở nhanh Ctrl+P (fuzzy), tìm toàn workspace Ctrl+Shift+F (song song)
- [x] Tìm trong file Ctrl+F (tô mọi kết quả, Enter/Shift+Enter, F3/Shift+F3, phân biệt hoa thường)
- [ ] Thay thế trong file
- [x] Breakpoint tự dời khi thêm/xóa dòng phía trên (gửi lại cho debugger nếu đang debug)
- [ ] Tô màu theo vùng nhìn thấy cho file rất lớn (hiện tô cả file, có cache theo revision)
- [ ] Undo theo nhóm, đa con trỏ (chưa cần — AI sửa code)

## 4. Ctrl+F12: hàm nào gọi

- [x] Phím Ctrl+F12 (⌘F12 trên macOS), Alt+Shift+H, chuột phải → Show callers
- [x] Dùng LSP `callHierarchy/incomingCalls` khi server hỗ trợ (vị trí UTF-16 ↔ ký tự đúng)
- [x] Không có LSP: tìm văn bản song song, phân biệt lời gọi / định nghĩa, bỏ qua comment và chuỗi, biết hàm bao quanh (method C#, method/arrow function TS), chỉ tìm trong cùng họ ngôn ngữ
- [x] Popup danh sách: "Hàm gọi GetOrders", file:dòng, hàm gọi, đoạn code; ↑/↓/Enter/Esc
- [x] F12: tới định nghĩa (LSP `textDocument/definition`, Location và LocationLink; không có thì tìm văn bản)
- [x] Test với server thật: TypeScript 7 `tsc --lsp`, TypeScript 5 + typescript-language-server (callers của `load()` = `ngOnInit`, `refresh`)
- [~] C#: csharp-ls / OmniSharp (code + test có sẵn, tự bỏ qua khi máy không có dotnet)
- [ ] Cây gọi nhiều tầng (gọi của gọi)

## 5. Run

- [x] Tự nhận cấu hình: csproj Web/Exe → `dotnet watch run --project …`; Angular → `ng serve --port 4200`; React/vite → `npm run dev`; Vue, Node; cấu hình Full stack (compound)
- [x] `.hutaca/launch.toml` để sửa tay (nút bánh răng tạo file từ cấu hình tự nhận); README có ví dụ và có test đảm bảo ví dụ đúng
- [x] Chạy trong shell, thêm `node_modules/.bin` vào PATH, thêm thư mục cài .NET/Homebrew (app GUI trên macOS không thấy PATH của shell)
- [x] Output theo dòng, bỏ mã màu ANSI, giữ cuối dòng khi có `\r` (thanh tiến trình)
- [x] Stop dừng cả cây tiến trình (process group + SIGTERM rồi SIGKILL; Windows `taskkill /T /F`)
- [x] Lỗi build MSBuild và `tsc` → Problems + gạch chân trong editor, bỏ trùng
- [x] Terminal đơn giản (chạy lệnh, `cd`, `clear`)
- [ ] Terminal thật (PTY) cho chương trình tương tác
- [ ] Mở trình duyệt khi dev server sẵn sàng (chỉ Run; Debug đã tự mở)

## 6. Debug (DAP)

- [x] Client DAP: khung Content-Length, seq/request_seq, sự kiện, reverse request
- [x] Bắt tay đúng thứ tự: initialize → launch → `initialized` → setBreakpoints → configurationDone (launch trả lời trễ vẫn được)
- [x] `startDebugging` của js-debug (phiên con qua cùng cổng TCP)
- [x] Breakpoint, Continue, Pause, Step over/into/out, call stack (chọn frame), scopes, biến mở rộng được
- [x] Test với adapter giả qua pipe (bắt tay, dừng ở breakpoint, stack, biến, phiên con)
- [~] .NET: `dotnet build` rồi netcoredbg `--interpreter=vscode` chạy `bin/Debug/<tfm>/<App>.dll` (chưa chạy được với netcoredbg thật trong môi trường build — mạng chặn tải)
- [~] Angular/React: chạy dev server, đợi URL trả lời, rồi js-debug mở Chrome (`pwa-chrome`) với `webRoot` (chưa chạy được với js-debug thật, cùng lý do)
- [~] Full stack: debug thành viên .NET đầu tiên, chạy các thành viên còn lại
- [ ] Debug đồng thời .NET và Chrome trong compound
- [ ] Watch, điều kiện breakpoint, logpoint, Debug Console để evaluate
- [ ] Attach vào tiến trình đang chạy
- [ ] netcoredbg cho macOS arm64 (Samsung chưa phát hành; cần build từ nguồn hoặc dùng Rosetta)

## 7. Ngôn ngữ và nền tảng

- [x] Tiếng Việt và English, đổi ngay trong app, mặc định theo `LANG`
- [x] Linux (X11 + Wayland), macOS, Windows (build và test qua CI)
- [x] Script cài debugger: `scripts/install-debuggers.sh` (macOS/Linux), `.ps1` (Windows)
- [ ] Gói cài: `.dmg` ký số, `.msi`, AppImage/Flatpak

## 8. Kiểm tra

- [x] Test đơn vị: rpc 5, core 31, runner 4, lsp 4, dap 3, app 11 (workspace mẫu `examples/onetech`: Ctrl+F12, F12, breakpoint, run + Problems, terminal, đóng tab chưa lưu)
- [x] Test với language server thật (`crates/lsp/tests/real_servers.rs`, tự bỏ qua khi máy không có)
- [x] Workspace mẫu `examples/onetech` giống ảnh thiết kế (OneApi .NET, web-admin Angular, web-shop React)
- [x] Ảnh chụp giao diện so với thiết kế (agent kiểm tra riêng)
- [ ] Test tích hợp với netcoredbg và js-debug thật trên CI
