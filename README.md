# Hutaca IDE

IDE nhẹ viết bằng Rust, chỉ để **chạy và debug** web (Angular, React) và C# (.NET). Code thì để AI viết; Hutaca lo phần chạy, đặt breakpoint, xem biến, và trả lời câu hỏi "ai gọi hàm này?" bằng **Ctrl+F12**.

*A light Rust IDE to run and debug web (Angular/React) and C# apps. English summary at the end.*

![Hutaca IDE](docs/screenshot.png)

## Tính năng

- **Run & Debug** (khung bên phải, có thanh icon dọc riêng: Run, Debug, Ports, Test Explorer): tự nhận cấu hình từ workspace (`*.csproj` web/exe → `dotnet watch run`, `angular.json` → `ng serve --port 4200`, vite → `npm run dev`, cộng một cấu hình *Full stack* chạy cả backend và frontend). Sửa trong `.hutaca/launch.toml`.
  - ▶ Run: chạy lệnh, log trong tab Output, lỗi build (MSBuild, `tsc`) vào tab Problems và gạch chân trong editor.
  - ▷ Debug (F5): .NET qua **netcoredbg** (DAP), Angular/React qua **js-debug** (DAP, mở Chrome). Breakpoint (click lề trái hoặc F9), F10/F11/Shift+F11, call stack, biến (mở rộng được), Continue/Pause/Stop.
  - ■ Stop: dừng cả cây tiến trình (`dotnet watch`, `ng serve` đều sinh tiến trình con).
  - 🌐 Ports: địa chỉ app đang nghe (đọc từ log `dotnet run`, `ng serve`, Vite, vue-cli rồi thử kết nối TCP), chấm xanh khi đã sẵn sàng, nút mở trình duyệt / copy; số cổng hiện trên icon. Trước khi Run, cổng app cần (từ `--port`/`--urls`, `launchSettings.json`, script npm, `vite.config.*`) mà đã bị chiếm thì Hutaca hỏi trước.
  - 🧪 Test Explorer: tìm test không cần build trong dự án test (`.csproj` có `Microsoft.NET.Test.Sdk`; `package.json` có `vitest`, `jest`, hoặc `karma` + `jasmine-core`). C#: `[Fact]`, `[Theory]`, `[Test]`, `[TestCase]`, `[TestMethod]` (cả `Skip`, `[Ignore]`, `DisplayName`, class lồng nhau); JS/TS: `describe` / `it` / `test` lồng nhau, `.skip`, `.only`, `.todo`, `.each`. Cây dự án → class / file → test, lọc theo tên và `@dotnet`, `@vitest`, `@jest`, `@karma`, `@skipped`; bấm vào test thì mở đúng dòng; sửa file thì cây tự cập nhật.
    - Chạy tất cả / chỉ test lỗi / một dự án, file, class, `describe` hay một test (nút ▶ hiện khi rê chuột, hoặc bấm dấu ở lề trái editor). Kết quả đọc từ báo cáo có cấu trúc của chính công cụ: `dotnet test --logger trx` (lọc bằng `--filter`), Vitest `--reporter=json`, Jest `--json` (lọc bằng `-t`); Karma (`ng test`) không có báo cáo JSON nên chạy cả dự án và đọc các khối `FAILED`.
    - ✓ / ✗ / ○ trên cây và ở lề trái editor, số test lỗi trên icon, `✓ N ✗ M` ở status bar; thẻ chi tiết có thông báo lỗi, từng dòng dữ liệu của Theory / `each`, và vị trí lỗi bấm được. Build hỏng thì lỗi vào tab Problems.
    - Debug test (nút 🐞 cạnh ▶ khi rê chuột, nút *Debug* trên thẻ chi tiết, chuột phải dấu test ở lề trái → *Debug Test*, hoặc *Test: Debug Test at Cursor* trong Ctrl+Shift+P): dừng ở breakpoint trong test và trong code test gọi, xem biến như debug app. .NET: `dotnet test` với `VSTEST_HOST_DEBUG=1`, netcoredbg attach vào testhost khi nó in PID. Vitest / Jest: chạy dưới js-debug kiểu Node (một file một lúc, không timeout), theo vào worker, breakpoint đặt trong file `.ts` qua source map. Karma chạy trong trình duyệt nên chưa debug được.
  - 🔗 Attach to Process… (khung Debug hoặc *Debug: Attach to Process…* trong Ctrl+Shift+P): chọn một tiến trình .NET (netcoredbg) hoặc Node (js-debug, Hutaca bật inspector bằng SIGUSR1 / `process._debugProcess` như VS Code) đang chạy, gõ để lọc theo tên, PID, dòng lệnh. Stop thì chỉ tách debugger ra, chương trình vẫn chạy.
- **Ctrl+F12: hàm nào gọi hàm này** (cũng Alt+Shift+H, hoặc chuột phải → *Show callers*). Dùng language server (call hierarchy) khi có, không thì tìm theo văn bản song song trên mọi file cùng họ ngôn ngữ, bỏ qua comment và chuỗi. Danh sách mở ngay cạnh, ↑/↓/Enter để nhảy.
- **F12: tới định nghĩa** (LSP hoặc tìm văn bản). Từ khoá như `var` được bỏ qua.
- Editor gọn: tô màu C#, TS/JS, HTML, CSS, JSON, SQL…; lưu Ctrl+S; tìm trong file Ctrl+F; mở nhanh Ctrl+P; tìm toàn workspace Ctrl+Shift+F; Explorer; Git (nhánh, file đổi); Terminal thật (PTY, Ctrl+`): nhiều tab, màu 256/truecolor, chạy được vim/less/htop, chọn để copy, Ctrl+Shift+C/V, cuộn lịch sử. Thanh trạng thái: nhánh git, số lỗi/cảnh báo, cấu hình đang chạy, dòng/cột, ngôn ngữ, language server. Breakpoint đi theo dòng code khi sửa; hỏi trước khi đóng tab hoặc thoát mà chưa lưu.
- **Theo kịp AI agent**: file đang mở bị sửa từ bên ngoài (agent, `git checkout`, formatter) thì tự nạp lại; nếu tab cũng đang có thay đổi chưa lưu thì hiện cảnh báo *Nạp lại / Ghi đè*, và Ctrl+S không lặng lẽ ghi đè thay đổi của agent. File bị xoá thì báo, lưu để ghi lại.
- Soạn thảo: Tab / Shift+Tab thụt lề cả vùng chọn, Enter giữ thụt lề (thêm một mức sau `{ ( [`), Ctrl+/ comment, Alt+↑/↓ chuyển dòng, Shift+Alt+↑/↓ nhân đôi dòng, Ctrl+Shift+K xoá dòng; thụt lề (tab hay mấy dấu cách) đoán theo từng file. Thay thế Ctrl+H, đi tới dòng Ctrl+G, lưu tất cả Ctrl+Alt+S.
- **Format chuẩn cho JS/TS và C#** (Shift+Alt+F): gọi đúng công cụ của dự án để kết quả trùng với CI và máy đồng nghiệp: **Prettier** cho TS/JS/JSON/CSS/HTML/Markdown/YAML (của workspace trong `node_modules/.bin`, không có thì trên PATH); C# dùng **CSharpier** nếu dự án đã chọn (`.config/dotnet-tools.json` hoặc `.csharpierrc`), không thì language server, rồi `dotnet format` theo `.editorconfig`. Format cả văn bản chưa lưu, chạy nền, một lần Ctrl+Z; breakpoint và con trỏ đi theo dòng. *Format khi lưu* bật/tắt bằng nút `{ }` ở thanh trạng thái. Lệnh *Tạo cấu hình format chuẩn* ghi `.editorconfig` (luật .NET chuẩn, 2 dấu cách cho web, 4 cho C#), `.prettierrc.json` và `.hutaca/settings.toml` nếu còn thiếu, không ghi đè file có sẵn.
- **Bảng lệnh** (Ctrl+Shift+P hoặc F1): mọi lệnh kèm phím tắt, gõ để lọc (gõ không dấu cũng được: "format chuan"). Cũng là chỗ tra phím tắt.
- Explorer: chuột phải để tạo file / thư mục (gõ `a/b.ts` tạo luôn thư mục), đổi tên, xoá, copy đường dẫn; tab và breakpoint đi theo khi đổi tên. Chuột phải tab: đóng tab khác / bên phải / đã lưu, hiện trong Explorer.
- Cửa sổ nhỏ: bấm lại icon đang chọn ở thanh trái để ẩn/hiện khung bên. Cửa sổ hẹp hơn 1000px thì khung Run bên phải khởi động ở trạng thái thu gọn.
- Giao diện tiếng Anh (một ngôn ngữ duy nhất); nhớ workspace, tab đang mở, breakpoint và cấu hình đang chọn.
- macOS, Linux, Windows. Một file chạy ~15 MB, khởi động tức thì, vẽ bằng GPU (egui).

## Cài và chạy

Tải bộ cài ở trang [Releases](https://github.com/thanghuy/hutaca.ide.code/releases/latest):

| Hệ điều hành | File |
|---|---|
| Windows 10/11 (x64) | `Hutaca-<phiên bản>-windows-x64-setup.exe` (bộ cài: Start menu, icon desktop, thêm `hutaca` vào PATH, "Open with Hutaca" khi chuột phải thư mục), `…-windows-x64.msi` (cho mạng công ty chặn `.exe`, IT triển khai bằng `msiexec /i … /qn`), hoặc `…-portable.zip` |
| macOS 11+ (Apple silicon và Intel) | `Hutaca-<phiên bản>-macos-universal.dmg`: kéo vào Applications |
| Ubuntu/Debian | `hutaca_<phiên bản>_amd64.deb`: `sudo apt install ./hutaca_*_amd64.deb` |
| Linux khác | `hutaca-<phiên bản>-linux-x64.tar.gz` |

Bộ cài chưa ký số: Windows SmartScreen có thể hỏi (More info → Run anyway); macOS lần đầu mở bằng chuột phải → Open. Bộ cài do `.github/workflows/release.yml` build khi đẩy tag `v*` (script trong `packaging/`), kèm `SHA256SUMS.txt`, chứng thực nguồn gốc build và SBOM.

Mạng công ty chặn file `.exe`? Tải bản `.msi`. Edge báo *"isn't commonly downloaded"* là cảnh báo SmartScreen cho file mới chưa ký số, không phải virus. Antivirus hoặc mạng công ty báo virus? Xem [docs/SECURITY.md](docs/SECURITY.md): nguyên nhân, cách IT kiểm tra file, cài debugger offline, và kế hoạch ký số.

Hoặc chạy từ mã nguồn:

```bash
cargo run --release -p hutaca-ide -- path/to/workspace
# hoặc thử ngay workspace mẫu giống ảnh thiết kế:
cargo run --release -p hutaca-ide -- examples/onetech
```

Linux cần thêm `libxkbcommon-x11-0`. Hộp chọn thư mục dùng `xdg-desktop-portal`; không có thì gõ đường dẫn trong menu workspace.

Debugger và language server (tùy chọn, không có vẫn Run được và Ctrl+F12 vẫn chạy bằng tìm văn bản):

```bash
scripts/install-debuggers.sh          # macOS / Linux
pwsh scripts/install-debuggers.ps1    # Windows
```

Script tải **netcoredbg** và **js-debug** vào `~/.hutaca/tools`, và tùy chọn cài `csharp-ls` (dotnet tool) và `typescript-language-server`. Hutaca cũng tìm thấy `tsc --lsp` của TypeScript 7 trong `node_modules` của workspace.

| Công cụ | Dùng cho | Tìm ở |
|---|---|---|
| netcoredbg | Debug .NET | PATH, `~/.hutaca/tools/netcoredbg` |
| js-debug (`dapDebugServer.js`) | Debug Angular/React | `HUTACA_JS_DEBUG`, `~/.hutaca/tools/js-debug`, `js-debug-adapter` trên PATH |
| csharp-ls hoặc OmniSharp | Ctrl+F12 / F12 cho C# | PATH, `~/.dotnet/tools` |
| tsc ≥ 7, typescript-language-server, vtsls | Ctrl+F12 / F12 cho TS | `node_modules/.bin` của workspace, PATH |

## Phím tắt

| Phím | Việc |
|---|---|
| Ctrl+F12 (⌘F12) | Hàm nào gọi hàm dưới con trỏ |
| F12 | Tới định nghĩa |
| F5 / Ctrl+F5 / Shift+F5 | Debug (hoặc Continue) / Run / Dừng tất cả |
| F9 | Bật/tắt breakpoint |
| F10 / F11 / Shift+F11 | Step over / into / out |
| Ctrl+F, F3 / Shift+F3 | Tìm trong file, kết quả sau / trước |
| Ctrl+H (⌘⌥F) | Thay thế trong file |
| Ctrl+G | Đi tới dòng (`42` hoặc `42:7`) |
| Tab / Shift+Tab | Thụt lề / bớt thụt lề các dòng đang chọn |
| Ctrl+/ | Comment / bỏ comment |
| Alt+↑ / Alt+↓ | Chuyển dòng lên / xuống |
| Shift+Alt+↑ / ↓ | Nhân đôi dòng |
| Ctrl+Shift+K | Xoá dòng |
| Ctrl+Enter / Ctrl+Shift+Enter | Chèn dòng bên dưới / bên trên |
| Ctrl+L | Chọn dòng (bấm tiếp để chọn thêm) |
| Ctrl+] / Ctrl+[ | Thụt lề / bớt thụt lề dòng |
| Shift+Alt+F (Linux: cả Ctrl+Shift+I) | Format file |
| Ctrl+Shift+P, F1 | Bảng lệnh |
| Ctrl+P | Mở nhanh file |
| Ctrl+Shift+F | Tìm trong workspace |
| Ctrl+S / Ctrl+Alt+S / Ctrl+W | Lưu / lưu tất cả / đóng tab |
| Ctrl+Tab, Ctrl+PageDown / Ctrl+Shift+Tab, Ctrl+PageUp | Tab sau / tab trước |
| Ctrl+B / Ctrl+J | Ẩn/hiện khung bên / khung dưới |
| Ctrl+Shift+E / D / G | Explorer / Chạy & Debug / Git |
| Ctrl+O | Mở thư mục (hoặc gõ đường dẫn trong menu workspace) |
| Ctrl+` | Terminal |

Trên macOS dùng ⌘ thay Ctrl (trừ Ctrl+Tab, Ctrl+G, Ctrl+F5, Ctrl+`); bảng lệnh ghi phím theo kiểu Mac.

## Format code

| File | Công cụ (cái đầu tiên có) | Cấu hình đọc từ |
|---|---|---|
| TS, JS, JSON, CSS/SCSS, HTML, Markdown, YAML | Prettier của workspace → Prettier trên PATH → language server | `.prettierrc*`, `package.json#prettier`, `.editorconfig` |
| C# | CSharpier (khi dự án đã chọn) → language server → `dotnet format whitespace` | `.editorconfig`, `.csharpierrc*` |

Ghi đè trong `.hutaca/settings.toml` (mở bằng bảng lệnh → *Mở cài đặt*):

```toml
[format]
on_save = true      # format khi Ctrl+S / Ctrl+Alt+S
web = "auto"        # "auto" | "prettier" | "lsp" | "off"
csharp = "auto"     # "auto" | "csharpier" | "dotnet" | "lsp" | "off"

[run]
open_browser = false  # mở trình duyệt khi app web (Angular/React/Vue) đã nghe cổng
```

Thiếu công cụ thì Hutaca nói cần cài gì (`npm install --save-dev prettier`, .NET SDK, `dotnet tool install -g csharpier`) và không đụng vào văn bản.

## Cấu hình `.hutaca/launch.toml`

```toml
[[config]]
name = "OneApi"
kind = "dotnet"
command = "dotnet watch run --project backend/OneApi/OneApi.csproj"
cwd = "."
env = { ASPNETCORE_ENVIRONMENT = "Development" }
debug = { adapter = "netcoredbg", project = "backend/OneApi/OneApi.csproj" }

[[config]]
name = "web-admin"
kind = "angular"
command = "ng serve --port 4200"
cwd = "web-admin"
debug = { adapter = "js-debug", url = "http://localhost:4200", web_root = "web-admin" }

[[config]]
name = "Full stack"
kind = "compound"
members = ["OneApi", "web-admin"]
```

Nút bánh răng trong khung RUN (bên phải) tạo file này từ cấu hình tự nhận.

## Phát triển

```bash
cargo test --workspace     # test các crate, cả test với language server thật nếu cài
cargo clippy --workspace --all-targets -- -D warnings
```

CI có ba pipeline: `.github/workflows/ci.yml` chạy unit test (fmt, clippy, `cargo test`) trên Linux, macOS, Windows cho mỗi push lên `main` và mỗi pull request; `.github/workflows/release.yml` build file chạy và bộ cài (tag `v*`, hoặc chạy tay trong tab Actions); `.github/workflows/security-audit.yml` để Claude rà bảo mật mã nguồn bằng skill security-audit của Cloudflare (mỗi pull request, hằng tuần, hoặc chạy tay; xem [docs/SECURITY.md](docs/SECURITY.md#3-kiểm-tra-bảo-mật)).

Quy trình làm việc với Claude Code (BA → SPEC → DEV → TEST → QC → FIXBUG, một lệnh `/flow <mô tả việc>`): [docs/WORKFLOW.md](docs/WORKFLOW.md). Kiến trúc: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Design system (màu, chữ, khoảng cách, icon, component): [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md), xem trực tiếp bằng `cargo run -p hutaca-ide -- --design-system`. Danh sách việc (đã làm / sẽ làm): [docs/TASKS.md](docs/TASKS.md).

## English

Hutaca is a small, fast IDE for running and debugging web (Angular, React) and C# projects, for a world where AI writes most of the code. It detects run configurations, runs and stops whole process trees, debugs .NET with netcoredbg and the browser with js-debug (both over DAP), and answers **Ctrl+F12 — who calls this function?** through the language server's call hierarchy or, without one, a fast parallel text search. Build with `cargo run --release -p hutaca-ide -- <folder>`; install debuggers with `scripts/install-debuggers.sh`. MIT licensed. Fonts: Inter and JetBrains Mono (SIL OFL 1.1). Icons: [Codicons](https://github.com/microsoft/vscode-codicons) (CC BY 4.0). Design system: [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md), or run `hutaca --design-system`. Code signing policy: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).
