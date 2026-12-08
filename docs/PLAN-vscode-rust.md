# Kế hoạch: đưa VS Code sang Rust (bản không AI, tập trung code + chạy dự án)

Tài liệu phân tích, không có code. Nguồn tham chiếu: `microsoft/vscode` nhánh `main`, commit `a0a27bd3`
(nhánh làm việc cục bộ `feature/clone-vscode`).

## 1. Phạm vi

**Giữ:** mọi thứ phục vụ viết và đọc code (editor, workbench, tìm kiếm, git, terminal, debug, extension).
**Bỏ:** toàn bộ phần chat / AI / agent.
**Thêm:** chạy và debug dự án React, Angular, Vue (và họ hàng: Next, Nuxt, Svelte, Vite thuần) và .NET
mà không phải viết cấu hình.

### 1.1 Phần AI bị cắt (đo trên mã nguồn, không tính test)

| Vị trí | Số dòng | Nội dung |
|---|---|---|
| `workbench/contrib/chat`, `inlineChat`, `sessions`, `mcp`, `chatWindow`, `remoteCodingAgents`, `agentsVoice`, `aiToolUsage`, `sessionChanges`, `canvases`, `speech`, `editTelemetry` | ~654k | Khung chat, inline chat, agent sessions, MCP, giọng nói |
| `src/vs/sessions` | ~108k | Ứng dụng Agent Sessions riêng |
| `platform/agentHost` (+ `agentPlugins`, `chat`, `mcp`, `localTranscription`, …) | ~395k | Tiến trình agent host |
| `workbench/services/{sessions,agentHost,chat,ai*}` | ~11k | Service cho AI |
| `workbench/api/common/*chat*|*mcp*|*languageModel*|*agent*` | ~7k | API extension cho chat / LM |
| `vscode-dts`: 34 file proposed API về chat, LM, MCP, agent | | |
| `extensions/copilot`, `terminal-suggest` (AI gợi ý lệnh) | ~420k | Extension có sẵn |

`src/vs` giảm từ **~2,48 triệu** xuống **~1,3 triệu** dòng (giảm ~47%). Bỏ thêm telemetry, experiments
(tas-client), surveys, issue reporter, Settings Sync, dev tunnels, Marketplace, update service thì còn
khoảng **1,2 triệu**. Đó là khối lượng thật phải chuyển.

### 1.2 Cách bỏ chat cho sạch

- Không dịch các file trên; trong `workbench.common.main.ts` và `workbench.desktop.main.ts` đây đã là các
  dòng `import './contrib/chat/...'` tách biệt (dòng 232–260, 430–432 và 205–221), nên ranh giới rõ.
- Những chỗ khác có chạm vào chat (khoảng 24 file trong editor/terminal/debug/scm: nút "Ask AI", "Fix with
  Copilot", context menu) thì bỏ luôn nhánh đó khi port.
- **API extension:** xoá namespace `vscode.lm`, `vscode.chat`, `vscode.mcp` khỏi bề mặt API, nhưng để lại
  **stub trả rỗng** (không có model, đăng ký participant không làm gì). Nhiều extension thường (GitLens,
  Python…) có gọi thử `vscode.lm`; stub giữ cho chúng không vỡ khi kích hoạt.
- Inline completion (`editor/contrib/inlineCompletions`) **giữ**: đó là API editor chung, không phải chat.

## 2. Hiện trạng VS Code (sau khi cắt AI)

| Tầng | Còn lại | Ghi chú |
|---|---|---|
| `workbench` | ~800k | notebook 67k, terminal + terminalContrib 72k, debug 37k, extensions 22k, testing 22k, preferences 17k, tasks 16k, search 15k, scm 15k, files 14k |
| `platform` | ~185k | files, storage, configuration, keybinding, contextkey, terminal, extensionManagement… |
| `editor` | 211k | piece tree, cursor, diff, tokenization, ~60 tính năng con, view DOM + renderer GPU thử nghiệm |
| `base` | 110k | event, lifecycle, async, ipc, json, glob, fuzzy, diff |
| API extension | `vscode.d.ts` 21,5k dòng; `extHost.protocol.ts` 90 `MainThread*` + 83 `ExtHost*` (trong đó 25 shape là chat / LM / MCP / agent, bỏ được) | |
| `cli/` | 35k dòng Rust | dùng lại được (MIT) |

Mô hình tiến trình: Electron main, renderer, shared process, **extension host Node**, pty host, file watcher.

## 3. Hướng kiến trúc

| Hướng | Kết luận |
|---|---|
| Dịch máy TS → Rust | Loại: GC, closure, event, DI runtime, structural typing không chuyển được |
| Viết lại, bỏ extension (kiểu Zed) | Mất hệ sinh thái |
| Thay Electron bằng Rust, giữ UI web (kiểu Tauri) | Nhanh nhưng UI không phải Rust |
| **Lõi + UI Rust, giữ extension host Node, chạy dự án native trong Rust** | **Đề xuất** |

Extension host đã là tiến trình riêng nói chuyện qua RPC nhị phân (`rpcProtocol.ts`). Rust chạy bản build
`extensionHostProcess` của Code-OSS nguyên vẹn và cài phía `MainThread*`. Riêng **Run & Debug** cho
React / Angular / Vue / .NET làm **native trong Rust** (không qua extension) vì đó là tính năng chính: phải
nhanh, không cần cài gì thêm, và chạy được cả khi chưa bật extension host.

## 4. Ánh xạ sang Rust

| VS Code | Rust | Ghi chú |
|---|---|---|
| `base` event / lifecycle / cancellation | channel/signal, `Drop`, tokio + `CancellationToken` | Thiết kế lại, không dịch `Emitter` |
| DI (`instantiation`, 739 service) | registry service tường minh, `Arc<dyn Trait>` | |
| `contextkey` (`when`) | port y hệt | keybinding và extension phụ thuộc |
| `keybinding` | port resolver; bố cục phím qua xkbcommon / Win32 / macOS | đọc được `keybindings.json` |
| `configuration` | JSONC nhiều tầng + JSON schema | mang settings của VS Code sang được |
| `files` / watcher | `notify` + lớp gộp sự kiện | |
| `storage` | `rusqlite` | |
| `search` | `grep-searcher`, `ignore`, `globset` (thư viện của ripgrep) | kết quả giống VS Code |
| text buffer | port piece tree + interval tree + edit stack | giữ đúng EOL, BOM |
| cursor, word ops, multi-cursor, snippet | port | `language-configuration.json` phải đúng |
| diff | port `defaultLinesDiffComputer` | |
| tokenization | port vscode-textmate trên crate `onig`; tree-sitter native | |
| theme / icon theme | đọc đúng JSON của VS Code | theme trên Open VSX dùng được |
| vẽ editor | wgpu + atlas glyph (tham khảo `editor/browser/gpu`), cosmic-text / parley | IME, bidi, ligature |
| workbench | GPUI hoặc egui | xem rủi ro |
| terminal | portable-pty + alacritty_terminal / vte | Hutaca có `term` |
| tasks (`problemMatcher.ts`, `taskConfiguration.ts`) | port | nền của mục 5 |
| debug (`debugModel`, `breakpoints`, `debugConfigurationManager`) | port; client DAP | Hutaca có `dap` |
| git | gix / git2 + extension `git` qua extension host | |
| webview | `wry` + custom scheme thay `vscode-resource` | |
| quản lý extension | VSIX + **Open VSX** | không dùng Marketplace của Microsoft |

## 5. Run & Debug không cần cấu hình: React, Angular, Vue, .NET

Mục tiêu: mở thư mục, bấm **▶ Run** hoặc **F5**, dự án chạy và debug được; dự án có cả backend .NET lẫn
frontend thì có sẵn cấu hình **Full stack**.

VS Code hiện để việc này rải rác: extension `npm` (đọc script, đoán package manager trong
`preferred-pm.ts`, CodeLens trên `package.json`), `tasks` (problem matcher `$tsc`, `$msCompile`, `$eslint-*`),
`js-debug` (tải về theo `product.json`), còn .NET thì phải cài C# Dev Kit (giấy phép chỉ cho sản phẩm
Microsoft). Người dùng mới thường phải tự viết `launch.json`. Bản Rust gom tất cả về một chỗ.

### 5.1 Nhận diện dự án

Quét workspace (kể cả monorepo) để tìm **mục chạy được**:

| Loại | Dấu hiệu | Lệnh mặc định | Cổng mặc định |
|---|---|---|---|
| Angular | `angular.json` hoặc dep `@angular/core` | `ng serve` (qua script `start`) | 4200 |
| Nx | `nx.json`, `project.json` | `nx serve <project>` cho từng app | theo project |
| React + Vite | dep `react` + `vite` | script `dev` | 5173 |
| React (CRA / craco) | `react-scripts` / `@craco/craco` | script `start` | 3000 |
| Next.js | dep `next` | `next dev` | 3000 |
| Vue + Vite | dep `vue` + `vite` | script `dev` | 5173 |
| Vue CLI | `@vue/cli-service`, `vue.config.js` | `vue-cli-service serve` | 8080 |
| Nuxt | dep `nuxt` | `nuxt dev` | 3000 |
| Svelte / SvelteKit | `svelte.config.js` | script `dev` | 5173 |
| Node API (Express, Nest) | `@nestjs/core`, `express`, script `start:dev` | script tương ứng | đọc từ log |
| ASP.NET Core / Web API | `.csproj` có `Sdk="Microsoft.NET.Sdk.Web"` | `dotnet watch run` | từ `launchSettings.json` |
| Console / Worker .NET | `OutputType Exe` | `dotnet run` | |
| Blazor Server / WASM | `Microsoft.NET.Sdk.BlazorWebAssembly`, `Components` | `dotnet watch run` | từ `launchSettings.json` |
| ASP.NET + SPA | `SpaRoot` / `SpaProxyServerUrl` trong `.csproj` | backend + frontend thành một cặp | |
| .NET Aspire | dự án `*.AppHost` (`IsAspireHost`) | chạy AppHost, mở dashboard | |
| Test .NET / JS | `Microsoft.NET.Test.Sdk`; `vitest`, `jest`, `karma` | đưa vào Test Explorer | |

Quy tắc:
- **Package manager** theo lockfile: `pnpm-lock.yaml` → pnpm, `yarn.lock` → yarn, `bun.lock(b)` → bun,
  còn lại npm. Workspace pnpm / yarn / npm / turborepo thì gom theo từng package con. Port logic
  `preferred-pm.ts`.
- **Script ưu tiên:** `dev` > `start` > `serve`; hiện thêm mọi script khác trong danh sách để chạy tay
  (như CodeLens "Run | Debug" trên `package.json` của VS Code).
- **.NET:** đọc `.sln` / `.slnx` để biết dự án nào là "startup"; mỗi profile trong
  `Properties/launchSettings.json` thành một mục (lấy `applicationUrl`, `environmentVariables`,
  `launchBrowser`, `launchUrl`). Kiểm tra `global.json` để chọn đúng SDK.
- **Full stack:** tự ghép backend .NET với frontend khi thấy liên kết: `proxy.conf.json` của Angular,
  `server.proxy` trong `vite.config.*`, `SpaProxyServerUrl`, hoặc cùng thư mục cha.

### 5.2 Trước khi chạy: tự lo phần chuẩn bị

- Thiếu `node_modules` → hỏi một lần rồi chạy `pnpm/yarn/npm install`; lockfile mới hơn `node_modules` → nhắc.
- Thiếu `obj/project.assets.json` → `dotnet restore`.
- Kiểm tra phiên bản: `.nvmrc` / `engines.node` / `.node-version` với `node` hiện có; `global.json` với
  `dotnet --list-sdks`. Sai thì báo rõ phải cài bản nào, không để lỗi build mơ hồ.
- Nạp `.env`, `.env.local`, `.env.development` (theo quy ước của Vite / Next / CRA) vào môi trường tiến trình.
- Cổng đang bị chiếm → báo tiến trình nào chiếm, đề nghị dừng hoặc chọn cổng khác.
- Chứng chỉ HTTPS dev của .NET chưa tin cậy → đề nghị `dotnet dev-certs https --trust`.

### 5.3 Khi chạy

- **Biết lúc nào "sẵn sàng" bằng cách đọc log**, không đoán cổng: bắt dòng `Local: http://localhost:5173`
  (Vite), `Angular Live Development Server is listening on`, `ready - started server on` (Next),
  `Now listening on: https://localhost:7001` (ASP.NET). Có URL thật thì mới mở trình duyệt hoặc gắn debugger.
  Cổng mặc định ở bảng 5.1 chỉ là dự phòng.
- **Problem matcher** port từ `problemMatcher.ts`: `$tsc`, `$tsc-watch`, `$msCompile`, `$eslint-stylish`,
  thêm matcher cho lỗi Vite / esbuild / Angular CLI / webpack. Lỗi vào Problems, gạch chân trong editor,
  click được.
- Mỗi mục chạy một tab Output riêng có màu ANSI; nút **Restart**, **Stop** (dừng cả cây tiến trình:
  `dotnet watch`, `ng serve` đều sinh tiến trình con), **Open in browser**.
- Tiến trình chết bất thường → thông báo kèm 20 dòng log cuối và nút chạy lại.
- Thanh trạng thái: mục đang chạy, URL, số lỗi; bấm để đổi mục.

### 5.4 Debug

| Dự án | Debug adapter | Cách gắn |
|---|---|---|
| React / Angular / Vue / Svelte (trình duyệt) | **js-debug** (MIT, chạy được độc lập qua `dapDebugServer.js`) | Mở Chrome / Edge với source map khi log báo sẵn sàng; sửa `sourceMapPathOverrides` sẵn cho `webpack://`, `/@fs/`, `vite` |
| Next / Nuxt (SSR) | js-debug | Gắn cả phía Node (server) và trình duyệt (client) thành một phiên ghép |
| Node API | js-debug | `--inspect` + attach tự động vào tiến trình con |
| ASP.NET, console, worker | **netcoredbg** (không dùng vsdbg vì giấy phép) | Launch dll sau `dotnet build`, hoặc attach vào tiến trình của `dotnet watch` |
| Blazor WASM | proxy debug của Blazor + js-debug | Rủi ro cao, để giai đoạn sau |
| Test | cùng adapter | "Debug test" từ Test Explorer / CodeLens |

- Cấu hình **Full stack** debug cả hai bên cùng lúc (compound), một nút Stop dừng tất.
- Breakpoint, call stack, biến, watch, debug console, logpoint, breakpoint có điều kiện: port từ
  `debugModel.ts` / `breakpoints.ts`.

### 5.5 Tương thích cấu hình sẵn có

- **Đọc `.vscode/launch.json` và `.vscode/tasks.json`** nếu dự án đã có: các nhóm đang dùng VS Code mở
  bằng IDE này vẫn chạy y nguyên. Hỗ trợ biến `${workspaceFolder}`, `${file}`, `${env:...}`,
  `${input:...}`, `preLaunchTask`, `compounds`.
- Cấu hình tự nhận được có lệnh **"Lưu thành launch.json"** để sửa tay khi cần.
- Không bao giờ ghi đè file cấu hình có sẵn.

### 5.6 (Tuỳ chọn) Tạo dự án mới

Lệnh **"New project"** gọi đúng công cụ chính thức: `npm create vite@latest` (React / Vue / Svelte),
`ng new`, `npx create-next-app`, `npx nuxi init`, `dotnet new webapi|blazor|console|aspire`. Tạo xong mở
luôn và chạy được ngay theo 5.1.

## 6. Lộ trình

| Giai đoạn | Thời gian (đội 5–10 người) | Việc |
|---|---|---|
| 0. Nền móng | 1–2 tháng | Ghim phiên bản; port test của VS Code làm đặc tả (textModel, cursor, diff, piece tree, problemMatcher, contextkey); kiểm thử đối chiếu TS ↔ Rust |
| 1. Lõi không giao diện | 3–6 tháng | base, buffer, cursor, diff, search, TextMate, folding, indent, contextkey, keybinding, configuration |
| 2. Editor + workbench | 4–8 tháng | Vẽ editor, IME, layout, Explorer, Quick Open, Command Palette, settings, theme, search, terminal, git |
| 3. Run & Debug (mục 5) | 3–4 tháng, chạy song song với 2 | Nhận diện, chuẩn bị, chạy, problem matcher, debug, đọc `launch.json` / `tasks.json`, Test Explorer |
| 4. Tương thích extension | 6–12 tháng | Extension host Node, `MainThread*` theo ưu tiên: commands, configuration, documents, language features, window, debug, tasks, terminal, SCM, tree view, webview. Stub cho API chat / LM |
| 5. Mở rộng | sau đó | Notebook, remote / server (ghép `cli/`), Blazor WASM debug, đa cửa sổ, accessibility |

Bỏ AI làm tổng thời gian giảm từ ~2–3 năm còn **~1,5–2,5 năm**. Giai đoạn 3 cho ra giá trị sớm nhất,
và Hutaca đã có sẵn một phần (nhận diện `.csproj` / Angular / Vite / Vue, netcoredbg, js-debug).

### 6.1 Thứ tự làm (chốt 2026-12)

Giao diện chỉ tiếng Anh, không hỗ trợ nhiều ngôn ngữ (đã bỏ chuyển Việt/Anh khỏi Hutaca). Không cần lớp i18n
khi port: chuỗi của VS Code (`nls.localize`) giữ nguyên tiếng Anh.

**Làm trước: giai đoạn 0 + 1 (lõi editor không giao diện), trong crate mới `crates/text`.**

Lý do:
- Mọi thứ phía sau đứng trên nó: editor vẽ bằng GPU, multi-cursor, decoration (breakpoint, gạch lỗi, dòng
  debug), đồng bộ tăng dần với LSP, và sau này đồng bộ tài liệu với extension host.
- Editor hiện tại của Hutaca dựa trên `egui::TextEdit` và `String`: sửa giữa file lớn phải chép cả chuỗi, không
  có multi-cursor, phải tự vá (Tab xoá vùng chọn, tô màu cả file). Đây là chỗ yếu nhất so với VS Code.
- Không phụ thuộc lựa chọn UI (egui hay GPUI), nên làm ngay được trong khi giai đoạn 2 còn cân nhắc.
- Run & Debug (giai đoạn 3) Hutaca đã có khoảng 60%, không phải nút thắt; khung Chạy bên phải và Test Explorer
  (theo bản demo) làm ở giai đoạn 2 khi dựng lại workbench.

Các mốc của giai đoạn 0 + 1:

| Mốc | Nội dung | Xong khi |
|---|---|---|
| M0 ✅ | Ghim VS Code `a0a27bd3`; công cụ chuyển test TS → bảng dữ liệu (input, thao tác, kết quả) | Chạy được bộ test mẫu: `tools/vscode-oracle` |
| M1 ✅ | Piece tree + bộ dựng (BOM, EOL, chuẩn hoá CRLF), tra dòng/cột ↔ offset | Qua test port từ `pieceTreeTextBuffer.test.ts` + fuzz đối chiếu với `String`: `crates/text` |
| M2 ✅ | Edit stack: áp nhiều edit một lần, undo/redo theo nhóm | Qua test `editableTextModel*` / `textChange` (chạy chính test VS Code, ghi lại input) + chuỗi undo/redo ngẫu nhiên so với `TextModel` của VS Code: `TextModel` trong `crates/text` |
| M3 ✅ | Cursor + selection + multi-cursor, thao tác từ, `language-configuration.json` (auto-close, onEnterRules, indent) | Qua test `cursor.test.ts` phần chọn lọc + 963 kịch bản (37 719 bước) chạy trên editor thật của VS Code, có cấu hình TypeScript và Python: `crates/text/src/cursor` |
| M4 ✅ | Decoration trên interval tree (đi theo khi sửa) | 280 kịch bản (11 550 bước) khớp `TextModel` thật của VS Code: thêm/thay/xoá decoration, sửa nhiều chỗ, undo/redo, đổi EOL; Breakpoint và Problems của Hutaca đi theo code khi sửa: `crates/text/src/decorations.rs`, `crates/core/src/follow.rs` |
| M5 ✅ | Diff (`defaultLinesDiffComputer`), tìm kiếm trong model | 58 fixture diff của chính VS Code và 518 cặp ngẫu nhiên khớp (thay đổi theo dòng, theo ký tự, khối di chuyển); 6000 truy vấn tìm kiếm khớp `TextModel` của VS Code; Format và nạp lại từ đĩa giữ breakpoint bằng diff mới: `crates/text/src/diff`, `crates/text/src/search.rs`, `follow::LineMap` |
| M6 ✅ | Thay `String` trong `Document` của Hutaca bằng `crates/text` | Toàn bộ test hiện có vẫn xanh; editor tự vẽ thay `TextEdit` của egui, gõ/Enter/Tab/ngoặc/multi-cursor/undo đi qua `hutaca_text::Editor`: `crates/app/src/editor.rs` |

## 7. Rủi ro

1. Giao thức extension host là API nội bộ, đổi theo từng bản: cần đồng bộ upstream và test hợp đồng.
2. Chữ, IME, bidi, accessibility: Chromium đang lo hộ, Rust phải tự làm. egui yếu ở phần này; thử GPUI.
3. Webview vẫn cần (`wry`) để chạy extension có giao diện, markdown preview.
4. Người dùng mong hành vi giống hệt VS Code.
5. Giấy phép: Code-OSS là MIT; tên / logo VS Code, Marketplace, C# Dev Kit, Pylance, vsdbg, Remote-SSH chỉ
   dành cho sản phẩm Microsoft. Dùng Open VSX, netcoredbg, csharp-ls / Roslyn LSP mã nguồn mở.
6. Debug Blazor WASM và SSR (Next / Nuxt) phức tạp hơn SPA thường; để sau.
7. Nhận diện dự án sai với cấu trúc lạ: luôn cho sửa tay và lưu thành `launch.json`.
