# Danh sách việc

Mục tiêu: IDE Rust nhẹ, mượt, chỉ để **chạy và debug** web (Angular, React) và C#; **Ctrl+F12** cho biết hàm nào gọi hàm hiện tại; giao diện đơn giản như ảnh thiết kế; chạy trên macOS, Linux, Windows.

`[x]` đã xong và có test hoặc đã kiểm tra bằng ảnh chụp · `[~]` có code nhưng chưa kiểm tra được với công cụ thật · `[ ]` chưa làm.

## 1. Nền tảng

- [x] Workspace Cargo 6 crate: `rpc`, `core`, `lsp`, `dap`, `runner`, `app` (binary `hutaca`)
- [x] Build release nhỏ: LTO thin, strip, panic=abort; dependency build tối ưu ngay cả bản dev
- [x] Giao diện egui/eframe (vẽ bằng GPU, một luồng UI, công việc nặng chạy ở luồng nền rồi đánh thức UI)
- [x] Font kèm theo: Inter + JetBrains Mono (đủ dấu tiếng Việt, ligature `=>`), giấy phép OFL
- [x] Design system ([DESIGN_SYSTEM.md](DESIGN_SYSTEM.md)): token màu/khoảng cách/bo góc/cỡ chữ/đổ bóng trong `theme.rs`, component dùng chung trong `widgets.rs`, catalogue sống `hutaca --design-system`; chữ đạt WCAG AA (có test)
- [x] Bộ icon chuẩn: Codicons (font icon của VS Code, CC BY 4.0), 79 icon theo ý nghĩa, test kiểm tra mọi glyph có trong font
- [x] Nhớ trạng thái: workspace, tab đang mở, breakpoint, cấu hình đang chọn
- [x] Dòng lệnh: `hutaca [THƯ MỤC] [FILE[:DÒNG]]…`, `--version`, `--help`
- [x] CI: fmt, clippy, test, build release trên Ubuntu, macOS, Windows — xanh cả ba
- [~] Release theo tag `v*` (Linux, macOS x64/arm64, Windows) — workflow có sẵn, chưa tag lần nào
- [~] Bảo mật bản phát hành ([SECURITY.md](SECURITY.md)): exe có thông tin phiên bản + manifest `asInvoker`; dừng tiến trình bằng Job Object thay `taskkill`; `SHA256SUMS.txt`, chứng thực nguồn gốc build, SBOM; script cài debugger kiểm tra SHA-256 và cài offline được
- [x] CI gọn: chỉ unit test (`ci.yml`) và build bản phát hành (`release.yml`, có quét Defender); Dependabot. Bỏ pipeline bảo mật riêng (cargo audit chạy tay)
- [~] Bộ cài MSI (wixl) và bộ cài Inno không nén, vì gateway Skyhigh/Trellix chặn bộ cài nén (`BehavesLike.Win32.ObfuscatedPoly`)
- [ ] Ký số Authenticode (SignPath, bước có sẵn trong `release.yml`, bật bằng biến `SIGNPATH_ORGANIZATION_ID`)
- [ ] Workspace Trust: chưa chạy `tsc`/language server/debugger trong `node_modules` của thư mục lạ cho tới khi người dùng tin cậy

## 2. Giao diện (theo ảnh thiết kế)

- [x] Thanh tiêu đề: logo, tên, menu workspace (đổi thư mục)
- [x] Viên "▸ OneApi · .NET ⌄" chọn cấu hình + ▶ Run, ▷ Debug, ■ Stop
- [x] Thanh debug khi đang dừng: Continue, Step over/into/out, Stop
- [x] Thanh hoạt động: trái Explorer, Search, Git (thanh cam mép trái); phải Run & Debug (thanh cam mép phải)
- [x] Bố cục mặc định: mã nguồn bên trái, Run & Debug bên phải; cửa sổ < 1000px thì khung phải thu gọn
- [x] Khung RUN & DEBUG: thẻ cấu hình (viền cam khi chọn, ▶/▷ trên từng thẻ), BREAKPOINTS ("Click lề trái editor để đặt"), DEBUGGER (.NET → netcoredbg, Angular/React → js-debug, có/không có)
- [x] Tab editor có nhãn ngôn ngữ (C#, TS…), dấu ● khi chưa lưu, breadcrumb `backend › OneApi › Controllers › OrdersController.cs`
- [x] Khung dưới: Output / Terminal / Problems (đếm lỗi), dòng gợi ý "Bấm ▶ Run hoặc Debug (F5)…"
- [x] Màn hình chào khi chưa mở file / chưa mở thư mục
- [x] So sánh với ảnh thiết kế bằng ảnh chụp tự động (Xvfb + xdotool)
- [x] Cửa sổ nhỏ (760×480): hai khung bên ẩn được, khung bên và khung dưới co theo cửa sổ
- [ ] Thanh tab cuộn ngang khi quá nhiều tab
- [~] Hiện ⌘ thay cho Ctrl trong chú thích phím trên macOS: bảng lệnh đã ghi kiểu Mac (⇧⌘P); vài chú thích khác vẫn ghi Ctrl

## 3. Editor (tối thiểu, vì AI viết code)

- [x] Mở/lưu (ghi file tạm rồi đổi tên, không mất dữ liệu), từ chối file nhị phân / quá 20 MB
- [x] Tô màu: C# (verbatim, interpolated, raw string), TS/JS (template, decorator), HTML, CSS, JSON, SQL, Markdown…
- [x] Lề trái: số dòng, chấm breakpoint, mũi tên dòng đang dừng; tô nền dòng hiện tại / dòng debug
- [x] Gạch chân lỗi (Problems), rê chuột xem nội dung
- [x] Menu chuột phải: Show callers, Go to definition
- [x] Hỏi trước khi đóng tab chưa lưu, và khi đóng cửa sổ còn file chưa lưu
- [x] Mở nhanh Ctrl+P (fuzzy), tìm toàn workspace Ctrl+Shift+F (song song)
- [x] Tìm trong file Ctrl+F (tô mọi kết quả, Enter/Shift+Enter, F3/Shift+F3, phân biệt hoa thường)
- [x] Thay thế trong file (Ctrl+H; ⌘⌥F trên macOS): thay từng chỗ rồi sang chỗ sau, thay tất cả trong một lần sửa
- [x] File bị sửa ngoài IDE (AI agent, git): tab chưa sửa tự nạp lại; tab đang sửa hiện *Nạp lại / Ghi đè* và Ctrl+S không ghi đè; file bị xoá được đánh dấu, lưu để ghi lại
- [x] Lệnh dòng: Tab/Shift+Tab trên vùng chọn (egui xoá vùng chọn), Enter giữ thụt lề, Ctrl+/, Alt+↑/↓, Shift+Alt+↑/↓, Ctrl+Shift+K; thụt lề đoán theo file, hiện ở thanh trạng thái
- [x] Đi tới dòng (Ctrl+G, hoặc bấm Dòng/Cột ở thanh trạng thái), lưu tất cả (Ctrl+Alt+S)
- [x] Explorer: tạo file/thư mục (cả thư mục rỗng hiện trong cây), đổi tên, xoá (hỏi trước), copy đường dẫn; tab, breakpoint, thư mục đang mở đi theo khi đổi tên
- [x] Menu chuột phải tab: đóng, đóng tab khác / bên phải / đã lưu (giữ tab chưa lưu), copy đường dẫn, hiện trong Explorer
- [x] Format chuẩn (Shift+Alt+F): Prettier cho web (workspace rồi PATH, rồi LSP), C# qua language server hoặc `dotnet format whitespace` theo `.editorconfig`; format cả văn bản chưa lưu, chạy nền, bỏ kết quả nếu đã gõ thêm; breakpoint và con trỏ đi theo dòng (diff theo dòng bỏ qua khoảng trắng); format khi lưu; lệnh tạo `.editorconfig` / `.prettierrc.json` / `.hutaca/settings.toml` chuẩn (không ghi đè)
- [~] CSharpier: chọn đúng lệnh theo phiên bản (`dotnet csharpier format` ≥ 1.0, `dotnet csharpier` 0.x, công cụ toàn cục), có test chọn công cụ; chưa chạy với CSharpier thật (môi trường build không cài được)
- [x] Bảng lệnh (Ctrl+Shift+P, F1): mọi lệnh kèm phím tắt, lọc mờ, gõ không dấu được; phím VS Code: Ctrl+Enter / Ctrl+Shift+Enter, Ctrl+L, Ctrl+] / Ctrl+[, Ctrl+Tab / Ctrl+PageUp/PageDown, Ctrl+B, Ctrl+J, Ctrl+Shift+E/D/G
- [ ] Tab trong ô Tìm nhảy sang ô Thay bằng
- [x] Breakpoint tự dời khi thêm/xóa dòng phía trên (gửi lại cho debugger nếu đang debug)
- [ ] Tô màu theo vùng nhìn thấy cho file rất lớn (hiện tô cả file, có cache theo revision)
- [x] Undo theo nhóm, đa con trỏ (M6: qua `crates/text`)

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
- [x] Output: dòng đều nhau, luôn cuộn theo dòng mới, chương trình thiếu thì gợi ý cài gì (dotnet → .NET SDK, ng → npm install), Stop ghi "đã dừng" chứ không báo lỗi
- [x] Lỗi build giữ riêng theo từng cấu hình (chạy cấu hình này không xoá lỗi của cấu hình kia)
- [x] Terminal thật (PTY, crate `hutaca-term`: portable-pty + vt100): nhiều tab, màu 16/256/truecolor, con trỏ theo chương trình, chọn chữ + copy/paste, cuộn lịch sử 10.000 dòng, Enter để mở lại shell đã thoát
- [x] Bộ cài: Windows `.exe` (Inno Setup, icon trong exe, PATH, menu chuột phải) + zip portable, macOS `.dmg` universal (Hutaca.app, ký ad hoc), Linux `.deb` + `.tar.gz`; workflow Release build khi đẩy tag `v*`
- [x] Giao diện làm lại: theme theo token (cỡ chữ 13/12/11, màu nhấn cam thay cho xanh mặc định của egui), thanh tiêu đề gọn, dropdown + menu riêng, tab editor, breadcrumb, thanh trạng thái, popup và toast
- [x] Mở trình duyệt khi dev server sẵn sàng (chỉ Run; Debug đã tự mở): `[run] open_browser` trong `.hutaca/settings.toml`, bật ở tab Ports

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

- [x] Giao diện chỉ tiếng Anh (bỏ chuyển ngôn ngữ Việt/Anh; không hỗ trợ nhiều ngôn ngữ)
- [x] Linux (X11 + Wayland): build, test, chạy và chụp màn hình
- [x] macOS, Windows: build và toàn bộ test qua CI (CI đã bắt và sửa 2 lỗi riêng của Windows: README có CRLF, `cmd` báo thiếu chương trình bằng mã 1)
- [ ] Chạy thử giao diện thật trên macOS và Windows (CI chỉ build và test, không mở cửa sổ)
- [x] Script cài debugger: `scripts/install-debuggers.sh` (macOS/Linux), `.ps1` (Windows)
- [ ] Gói cài: `.dmg` ký số, `.msi`, AppImage/Flatpak

## 8. Lõi editor (giai đoạn 1 của [PLAN-vscode-rust](PLAN-vscode-rust.md))

- [x] M0: `tools/vscode-oracle` chạy mã nguồn VS Code (ghim `a0a27bd3`) để sinh đáp án; biến 74 test của `pieceTreeTextBuffer.test.ts` thành dữ liệu, thêm 36 kịch bản ngẫu nhiên có seed và 38 trường hợp dựng buffer; đối chiếu từng câu trả lời của VS Code với chính văn bản (tìm ra 2 lỗi của VS Code)
- [x] M1: `crates/text`: piece table (buffer gốc chỉ đọc + buffer thêm vào), treap, `\r\n` không bao giờ bị tách giữa hai piece, gõ liên tiếp nối vào một piece; bộ dựng (BOM, EOL theo đa số, chuẩn hoá); dòng/cột ↔ offset theo byte UTF-8. Test: 664 trạng thái khớp VS Code, fuzz 150 seed × 200 thao tác so với `String`, 20 000 thao tác trên file 1 MB
- [x] M2: `TextModel` trong `crates/text`: áp một nhóm edit một lần (sắp xếp, báo chồng lấn, cho phép chạm nhau, chuẩn hoá xuống dòng như VS Code), undo/redo theo bước (nhóm nối vào bước đang mở tới khi `push_stack_element`, gộp thay đổi như `compressConsecutiveTextChanges`), giữ trạng thái con trỏ của editor, `version_id` / `alternative_version_id`, đổi EOL là một bước undo. Test: 123 nhóm edit (43 từ test VS Code), 129 ca gộp, 40 chuỗi × 60 bước undo/redo khớp VS Code; fuzz 200 seed undo/redo và 2000 seed gộp so với chuỗi thuần
- [x] M3: `crates/text/src/cursor`: cursor và selection (cột ảo khi lên/xuống, ký tự theo grapheme của VS Code, tab), multi-cursor (thêm, gộp, Alt+click, trên/dưới), di chuyển và xoá theo từ; gõ phím qua các lệnh của VS Code (Enter, tự đóng và gõ đè ngoặc/nháy, bao vùng chọn, ngoặc đóng tự lùi lề, Tab/Shift+Tab, Backspace theo tab stop, cắt/dán nhiều cursor, bỏ khoảng trắng tự thêm, bước undo theo kiểu gõ); `language-configuration.json` (đọc JSON có chú thích; regex JavaScript chạy bằng fancy-regex sau khi đổi nghĩa `\w`, `\s`, `\b`, `.`): onEnterRules, indentationRules (`autoIndent.ts`: thụt lề khi Enter, khi gõ ký tự đóng khối, khi Tab), cặp nhiều ký tự (`/**`, `${`, `f"`) đóng sau một bước undo, ngoặc nhiều ký tự trong cây ngoặc. Test: 37 719 bước (963 kịch bản, có TypeScript và Python) khớp editor thật của VS Code chạy trong Chromium, 25 test port/viết tay
- [x] M4: `crates/text/src/decorations.rs`: decoration trên interval tree (treap theo điểm đầu, mỗi nút biết điểm cuối lớn nhất của cây con, dịch chuyển chờ đẩy xuống): một edit chỉ lấy ra các decoration nó chạm, dời theo stickiness (cả `collapseOnReplaceEdit`, `forceMoveMarkers`) rồi cắm lại, phần sau dịch một lần. `TextModel` giữ decoration qua edit, undo/redo, đổi EOL (giữ dòng/cột); `deltaDecorations` (id cũ được dùng lại như VS Code), truy vấn theo vùng/theo dòng, owner. Hutaca: Breakpoint và Problems (build, language server) của file đang sửa đi theo code (`crates/core/src/follow.rs`: edit tách thành các thay đổi nhỏ bằng diff theo dòng, nhiều cursor không kéo các dòng ở giữa). Test: 11 550 bước (280 kịch bản) khớp `TextModel` của VS Code, fuzz so cây với danh sách thường, test app
- [x] M5: `crates/text/src/diff`: diff của VS Code (`defaultLinesDiffComputer`): căn dòng bằng quy hoạch động (Myers với file lớn) trên dòng đã bỏ khoảng trắng đầu/cuối, các heuristic dời và gộp thay đổi về ranh giới dòng/từ, diff ký tự trong từng khối, tìm khối dòng bị di chuyển; giữ đúng cả các chỗ lạ của VS Code (ở 3 cặp ngẫu nhiên, thay đổi của VS Code không dựng lại được văn bản: Rust y hệt). `crates/text/src/search.rs`: tìm chuỗi hoặc regex JavaScript (cờ `u`), phân biệt hoa thường, nguyên từ, nhóm, nhiều dòng, next/previous vòng lại, đường riêng của model cho chuỗi thường. Hutaca: Format và nạp lại từ đĩa đưa breakpoint và con trỏ theo code qua `follow::LineMap` (thay `text::map_lines` dùng `similar`). Test: 58 fixture của VS Code, 518 cặp ngẫu nhiên, 6000 truy vấn tìm kiếm khớp `TextModel` của VS Code, kiểm bằng đột biến
- [x] M6: editor của Hutaca dùng `crates/text`: `Document` giữ `hutaca_text::Editor` (piece tree, cursor, undo của VS Code), mở file giữ nguyên kiểu xuống dòng và BOM; `set_text` (format, replace all, nạp lại) chỉ sửa phần khác nên là một bước undo và cursor đi theo code; lệnh theo dòng (`hutaca_core::edit`) chạy thành một bước undo. Editor tự vẽ thay `TextEdit` của egui: chỉ vẽ các dòng đang thấy, nhiều cursor (Ctrl+Alt+↑/↓, Alt+click, Esc), chọn bằng chuột (kéo, đúp chọn từ, ba lần chọn dòng), copy/cut cả dòng khi không chọn gì và dán lại phía trên, IME. `language-configuration.json` của C#, Razor, TS/JS, HTML, CSS/SCSS, JSON, XML, Markdown, YAML, SQL lấy từ VS Code (`crates/core/languages`). Test: test cũ của app vẫn xanh, thêm test gõ/undo/multi-cursor/copy-dán/`set_text` trên egui không cửa sổ
- [x] M7: tab Ports ở khung phải (URL từ log, kiểm tra TCP, cổng bị chiếm, mở trình duyệt khi sẵn sàng)
- [x] M8: Test Explorer, tìm test (xUnit/NUnit/MSTest, Vitest/Jest/Jasmine) không cần build
- [x] M9: Test Explorer, chạy test và đọc kết quả (TRX, JSON Vitest/Jest, output Karma), gutter, status bar
- [x] M10: gỡ lỗi test (.NET attach netcoredbg qua `VSTEST_HOST_DEBUG`, Vitest/Jest dưới js-debug Node) và attach vào tiến trình .NET / Node đang chạy
- [ ] M11: `crates/text/src/textmate`: port vscode-textmate + Oniguruma + theme, khớp colorize-results của VS Code
- [ ] M12: tô màu tăng dần theo dòng trong editor, bỏ giới hạn 2 MB

## 9. Kiểm tra

- [x] Test đơn vị: rpc 5, core 48 (lệnh soạn thảo, thay thế, thao tác file, chọn công cụ format, ánh xạ dòng sau format, cấu hình chuẩn, bỏ dấu tiếng Việt, ví dụ settings trong README), runner 6 (cả Prettier và `dotnet format` thật, tự bỏ qua khi máy không có), lsp 5 (formatting với server giả), dap 3, term 8 (shell thật: lệnh, resize, Ctrl+C, scrollback, phím), app 30 (format giữ breakpoint, format khi lưu, bỏ kết quả cũ, tạo cấu hình, bảng lệnh; đồng bộ với đĩa, thay thế, Explorer tạo/đổi tên/xoá, tab, đi tới dòng, phím editor chạy qua egui thật; workspace mẫu `examples/onetech`: Ctrl+F12, F12, từ khoá, breakpoint đi theo dòng, tìm trong file, run + Problems theo cấu hình, Stop, chương trình thiếu, terminal, đóng tab chưa lưu)
- [x] Test với language server thật (`crates/lsp/tests/real_servers.rs`, tự bỏ qua khi máy không có)
- [x] Workspace mẫu `examples/onetech` giống ảnh thiết kế (OneApi .NET, web-admin Angular, web-shop React)
- [x] Ảnh chụp giao diện so với thiết kế (agent kiểm tra riêng; các lỗi nó tìm thấy đã sửa: khung tìm kiếm tự nở, Ctrl+Shift+F / Ctrl+` không nhận phím, Output lệch dòng và không cuộn theo, F12 báo sai thông điệp, Stop báo lỗi, chạy một cấu hình xoá lỗi của cấu hình khác, thoát mất file chưa lưu, Ctrl+O im lặng khi không có portal)
- [ ] Test tích hợp với netcoredbg và js-debug thật trên CI
