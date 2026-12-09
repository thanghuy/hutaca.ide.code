# Bảo mật, antivirus và mạng bảo mật cao

Tài liệu này giải thích vì sao `hutaca.exe` / bộ cài bị một số antivirus và mạng công ty báo là virus, những gì đã sửa trong repo, pipeline kiểm tra bảo mật, và việc cần làm để dùng được trong mạng bảo mật cao.

## 1. Vì sao bị báo virus

Hutaca không chứa mã độc. Các antivirus và EDR (Microsoft Defender for Endpoint, CrowdStrike, SentinelOne, Kaspersky, Bkav…) chặn nó vì **heuristic** (chấm điểm theo đặc điểm của file và hành vi), không phải vì trùng chữ ký virus. Các yếu tố làm điểm cao lên, xếp từ nặng nhất:

| # | Yếu tố | Vì sao bị nghi |
|---|---|---|
| 1 | **Không ký số (Authenticode)**, cả `hutaca.exe` lẫn `…-setup.exe` | File không rõ ai phát hành, chưa có "danh tiếng" (SmartScreen/cloud reputation). Mạng bảo mật cao thường chỉ cho chạy file đã ký bởi publisher được duyệt (AppLocker/WDAC). **Đây là nguyên nhân chính.** |
| 2 | File mới, ít người tải | Mô hình học máy trên cloud gắn nhãn kiểu `Trojan:Win32/Wacatac!ml`, `Program:Win32/Contebrew!ml` cho file lạ, chưa ký. |
| 3 | Bộ cài Inno Setup chưa ký | Inno Setup bị mã độc dùng nhiều, nên bộ cài Inno chưa ký bị nghi sẵn. |
| 4 | Thiếu thông tin phiên bản (Company, Copyright, OriginalFilename) và manifest | File "vô danh" bị chấm điểm cao hơn. *(đã sửa)* |
| 5 | Ứng dụng GUI chạy `taskkill /F /T` ẩn | Hành vi giống mã độc tắt tiến trình (antivirus, backup). *(đã sửa)* |
| 6 | Ứng dụng GUI chạy `cmd /C …`, PowerShell trong ConPTY, ẩn cửa sổ | Đúng chức năng của IDE (Run, Terminal) nhưng EDR theo dõi kiểu hành vi này. Không bỏ được; ký số làm nó được tin hơn. |
| 7 | Kèm `install-debuggers.ps1`: PowerShell tải file từ Internet rồi giải nén | Mẫu "download cradle". *(đã thêm kiểm tra SHA-256 và chế độ offline; nên ký luôn script)* |

Kết luận: các sửa trong repo giảm điểm heuristic, nhưng **chỉ ký số mới giải quyết triệt để** ở mạng bảo mật cao.

### Trường hợp đã gặp: `BehavesLike.Win32.ObfuscatedPoly.tc`

Tên `BehavesLike.*` là của **Skyhigh / Trellix Secure Web Gateway** (trước là McAfee Web Gateway): **proxy web của công ty** chạy giả lập file lúc tải về và chặn ngay ở gateway. Phân tích bản 0.1.1:

| File | Đặc điểm | Kết luận |
|---|---|---|
| `hutaca.exe` | entropy 6.4/8, có Rich header, import bình thường, không nén | Trông như chương trình biên dịch bình thường |
| `…-setup.exe` (Inno, nén LZMA) | Stub Delphi ~0.9 MB + **4.7 MB dữ liệu nén entropy 8.00**, không chữ ký | Đúng hình dạng mã độc bị pack, nên bị `ObfuscatedPoly` |

Đã sửa: bộ cài Inno **không nén** nữa (to gấp đôi, nhưng dữ liệu bên trong là chính `hutaca.exe`); thêm **bộ cài MSI** (`Hutaca-<phiên bản>-windows-x64.msi`): không phải file PE nên không chạy vào heuristic `BehavesLike.Win32`, và IT triển khai được (`msiexec /i Hutaca-….msi /qn`, Intune, GPO). MSI cài cho mọi người dùng (cần admin) và không thêm `hutaca` vào PATH. Trong lúc chờ, tải `…-portable.zip` (chỉ chứa `hutaca.exe`).

Nếu gateway vẫn chặn: IT gửi mẫu cho Skyhigh/Trellix (detection GAM `BehavesLike.*`: gửi URL bị chặn + dòng log, theo [hướng dẫn của Skyhigh](https://success.skyhighsecurity.com/Skyhigh_Secure_Web_Gateway_(On-Prem)/Secure_Web_Gateway_Product_Guide/Legacy_KB_Articles/Malware_Submission_-_How_to_submit_false_positive%2F%2Fnegative_samples_for_review/Support_-_Workflow_for_Malware_Sample_Submission)), hoặc thêm URL `github.com/thanghuy/hutaca.ide.code/releases/*` / hash SHA-256 vào danh sách cho phép của gateway. Người phát hành gửi cho Trellix theo địa chỉ trong [danh sách liên hệ false positive của VirusTotal](https://docs.virustotal.com/docs/false-positive-contacts). Ký số (mục 4) giúp GTI của Trellix tin file.

Kết quả thử ở mạng có Skyhigh/Trellix (bản 0.1.2): **MSI tải về được**, còn `…-setup.exe` vẫn bị chặn dù đã bỏ nén (gateway chặn chính stub Delphi chưa ký của Inno Setup). Ở mạng công ty, dùng MSI.

### Edge: "… isn't commonly downloaded. Make sure you trust … before you open it"

Đây là **SmartScreen** (danh tiếng file), không phải phát hiện virus: file mới, ít người tải, chưa ký số. Mỗi phiên bản mới đều bắt đầu lại từ đầu.

- Nếu máy cho phép: trong danh sách Downloads của Edge, rê chuột lên file → `…` → **Keep** → **Show more** → **Keep anyway**. Khi chạy, nếu Windows hỏi "Windows protected your PC" → **More info** → **Run anyway**.
- Nếu không có nút Keep anyway: công ty đã khóa bằng chính sách (`PreventSmartScreenPromptOverrideForFiles`). Đừng tìm cách vượt qua; nhờ IT duyệt file (theo hash SHA-256 trong `SHA256SUMS.txt`, hoặc theo publisher khi đã ký) hoặc cài giúp bằng `msiexec /i Hutaca-<phiên bản>-windows-x64.msi /qn`.
- Cách bỏ cảnh báo cho mọi người: **ký số** (mục 4). Chứng thư của SignPath Foundation dùng chung cho nhiều dự án nên thường đã có danh tiếng SmartScreen; file đã ký cũng được IT duyệt theo publisher một lần cho mọi phiên bản.

## 2. Rà soát luồng bảo mật

| Mức | Vấn đề | Trạng thái |
|---|---|---|
| Cao | Bản phát hành không ký số, không có checksum, không chứng minh được nguồn gốc build | Đã thêm `SHA256SUMS.txt`, chứng thực nguồn gốc build (GitHub attestation), SBOM. Bước ký số đã có sẵn trong `release.yml`, **bật khi có chứng thư** (mục 4). |
| Cao | Mở một thư mục lạ là Hutaca tự chạy `node_modules/.bin/tsc(.cmd) --version` *của thư mục đó* (để tìm language server) | **Chưa sửa.** Một repo độc có thể để file `tsc` giả và chạy code khi vừa mở. Đề xuất: "Workspace Trust" như VS Code: chỉ chạy công cụ trong workspace sau khi người dùng bấm tin cậy thư mục. |
| Trung bình | `git status` (chạy tự động) đọc `.git/config` của repo, có thể chạy chương trình trong `core.fsmonitor` | Đã sửa: luôn chạy với `-c core.fsmonitor=false`. |
| Trung bình | Script cài debugger tải bản mới nhất từ GitHub, không kiểm tra gì | Đã sửa: so SHA-256 với mã băm GitHub công bố cho file đó; sai thì dừng. Thêm `--from` / `-From` để cài offline. |
| Trung bình | Dừng tiến trình trên Windows bằng `taskkill /PID … /T /F` | Đã sửa: tiến trình chạy trong một Windows Job Object, Stop gọi `TerminateJobObject` (chỉ dùng lại `taskkill` nếu không tạo được job). |
| Thấp | `hutaca.exe` thiếu thông tin phiên bản, không có manifest | Đã sửa: Company, Copyright, OriginalFilename, InternalName; manifest `asInvoker` (không bao giờ đòi quyền admin), Windows 10/11, long path. Bộ cài cũng có thông tin phiên bản. |
| Thấp | `.hutaca/launch.toml` của workspace chạy lệnh tùy ý khi bấm Run/Debug | Đúng thiết kế (như `tasks.json` của VS Code): chỉ chạy khi người dùng bấm. Nên gộp vào Workspace Trust ở trên. |
| Thấp | Trình gỡ cài đặt (`unins000.exe`) do Inno tạo chưa ký | Cần `SignTool` của Inno khi có chứng thư dạng ký cục bộ; với SignPath có thể để sau. |
| OK | Debug adapter qua TCP | Chỉ lắng nghe `127.0.0.1`, không mở cổng ra mạng. |
| OK | Quyền chạy | Không cần admin; bộ cài mặc định cài cho người dùng hiện tại (`PrivilegesRequired=lowest`). |
| OK | Thư viện Rust | `cargo audit`: 411 crate, **không có lỗ hổng đã biết**; 3 cảnh báo "unmaintained" (`zbus_names`, `zvariant`, `zvariant_derive`, chỉ dùng trên Linux qua `rfd`). |

## 3. Kiểm tra bảo mật

### Pipeline `security-audit.yml` (Claude + skill security-audit của Cloudflare)

Claude rà mã nguồn theo skill [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (ghim theo commit trong `SKILL_REF`): trinh sát kiến trúc và ranh giới tin cậy, săn lỗi theo coverage ledger, mỗi nghi vấn được một agent khác cố bác bỏ, kết quả ghi vào `findings.json` và kiểm bằng validator của skill.

| Khi nào | Phạm vi | Profile |
|---|---|---|
| Pull request (đổi `crates/`, `scripts/`, `packaging/`, `tools/`, workflow, `Cargo.*`) | Chỉ phần PR thay đổi | `quick` |
| Thứ Hai hằng tuần | Cả repo | `standard` |
| Chạy tay (Actions → Security audit → Run workflow) | Cả repo hoặc các đường dẫn chọn | `quick` / `standard` / `deep` |

- **Fail** khi có lỗ hổng `confirmed` từ mức `high` trở lên (chạy tay chọn được mức khác), hoặc khi audit không ra `findings.json` hợp lệ. `needs_validation` không làm fail.
- Claude **chỉ đọc mã**: không build, không chạy test hay script của repo (runner không có sandbox như skill yêu cầu), không truy cập mạng; chỉ được chạy `git` đọc, `mkdir` và hai validator. Nghi vấn cần chạy code mới kết luận được thì để `needs_validation`.
- Log và Step Summary chỉ có **số lượng** theo mức độ, không có chi tiết, vì repo public.
- Cần secret `ANTHROPIC_API_KEY` (hoặc `CLAUDE_CODE_OAUTH_TOKEN`); không có thì job bỏ qua (PR từ fork và Dependabot cũng vậy vì không nhận secret). Tùy chọn: secret `SECURITY_AUDIT_REPORT_PASSPHRASE` để tải báo cáo (xem dưới).
- **Báo cáo** (`REPORT.md`, `FINDINGS-DETAIL.md`, `NEEDS-VALIDATION.md`, `findings.json`…): artifact của repo public ai đăng nhập GitHub cũng tải được, nên báo cáo chỉ được tải lên **khi đã mã hóa** bằng `SECURITY_AUDIT_REPORT_PASSPHRASE` (repo private thì tải bản thường). Giải mã:
  ```bash
  gpg -d security-audit.tar.gz.gpg | tar -xz
  ```
- Chi phí: mỗi lần chạy dùng nhiều agent con (tính theo API). `deep` tốn nhất; nếu chi phí PR cao, bỏ trigger `pull_request` trong workflow.
- Lỗ hổng tìm được: sửa qua *Security advisory* riêng tư, đừng mở issue công khai.

### Kiểm tra khác

CI còn unit test (`ci.yml`) và build bản phát hành (`release.yml`). Chạy tay:

- `cargo audit`: lỗ hổng đã biết trong thư viện Rust (RustSec).
- `release.yml` vẫn quét Microsoft Defender trước khi phát hành, và nếu có secret `VIRUSTOTAL_API_KEY` thì gửi mọi file lên VirusTotal (~70 engine; link báo cáo trong log).
- Dependabot (`.github/dependabot.yml`) vẫn mở PR cập nhật thư viện Rust và GitHub Actions mỗi tuần.

Khi Defender gắn cờ một file: xem tên mối đe dọa trong log. Nếu là false positive (thường có đuôi `!ml`), gửi file cho Microsoft (mục 5), đừng tìm cách "né" antivirus (đổi packer, mã hóa chuỗi…): làm thế còn bị chặn nặng hơn.

## 4. Ký số: việc cần làm để dùng được trong mạng bảo mật cao

Các lựa chọn, tính đến cuối 2026, cho một dự án mã nguồn mở ở Việt Nam:

| Cách | Chi phí | Ghi chú |
|---|---|---|
| **SignPath Foundation** (khuyên dùng) | Miễn phí cho mã nguồn mở | Repo public, giấy phép OSI (MIT là được), build tự động trên GitHub Actions, bật 2FA. Chứng thư đứng tên "SignPath Foundation"; README phải ghi *"Free code signing provided by SignPath.io, certificate by SignPath Foundation"* và có trang code signing policy. `release.yml` đã tích hợp sẵn. |
| Chứng thư OV từ CA (Certum, Sectigo, SSL.com, DigiCert…) | ~25–400 USD/năm | Từ 6/2023 khóa phải nằm trong HSM: dùng ký trên cloud của CA (SSL.com eSigner, DigiCert KeyLocker…) hoặc Azure Key Vault Premium + AzureSignTool. Certum có gói rẻ cho nhà phát triển mã nguồn mở. Chứng thư đứng tên bạn / công ty. |
| Azure Artifact Signing (Trusted Signing) | ~10 USD/tháng | Hiện chỉ cấp cho tổ chức ở Mỹ, Canada, EU, Anh và cá nhân ở Mỹ, Canada: **chưa dùng được từ Việt Nam**. |
| Chứng thư EV | Đắt hơn | Từ 2024 không còn được SmartScreen tin ngay; không đáng tiền hơn OV cho trường hợp này. |

### Bật ký số với SignPath

1. Đăng ký tại <https://signpath.org/apply.html>.
2. Trên SignPath: tạo project slug `hutaca-ide`, nối GitHub làm *trusted build system*, tạo signing policy `release-signing`, và hai *artifact configuration*:
   - slug `exe`:
     ```xml
     <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
       <zip-file>
         <pe-file path="hutaca.exe"><authenticode-sign/></pe-file>
       </zip-file>
     </artifact-configuration>
     ```
   - slug `setup`: như trên với `<pe-file path="Hutaca-*-windows-x64-setup.exe">`.
   - slug `msi`: `<msi-file path="Hutaca-*-windows-x64.msi"><authenticode-sign/></msi-file>` trong `<zip-file>`.
3. Trên GitHub (Settings → Secrets and variables → Actions):
   - Variable `SIGNPATH_ORGANIZATION_ID` (tùy chọn: `SIGNPATH_PROJECT`, `SIGNPATH_POLICY` nếu đặt tên khác).
   - Secret `SIGNPATH_API_TOKEN`.
4. Đẩy tag `v*`. Job `windows` ký `hutaca.exe` trước khi đóng gói, ký bộ cài, rồi kiểm tra chữ ký (fail nếu không hợp lệ). Không có biến trên thì vẫn build như cũ, không ký.

### Cách nhanh nhất: chứng thư OV của SSL.com (ký trên cloud, eSigner)

Không phải chờ duyệt dự án; chỉ chờ SSL.com xác minh danh tính (thường 1–5 ngày làm việc).

1. Mua **Code Signing Certificate** (loại OV/Individual Validation) trên ssl.com, chọn ký bằng **eSigner** (cloud, không cần USB token). Nộp giấy tờ xác minh (hộ chiếu/CCCD, có thể gọi video).
2. Khi chứng thư đã cấp: trong tài khoản SSL.com, vào đơn hàng → *Signing Credentials* → bật eSigner, đặt PIN, lấy **Credential ID** và **TOTP secret** (mã bí mật dạng QR/chuỗi base32, lấy lúc bật eSigner: lưu lại ngay).
3. Trên GitHub (Settings → Secrets and variables → Actions → *New repository secret*), thêm 4 secret:
   - `ES_USERNAME`: tên đăng nhập SSL.com
   - `ES_PASSWORD`: mật khẩu SSL.com
   - `ES_CREDENTIAL_ID`: Credential ID
   - `ES_TOTP_SECRET`: TOTP secret
4. Tạo tag mới. `release.yml` ký `hutaca.exe` (trước khi đóng gói), bộ cài `.exe` và MSI bằng action `sslcom/esigner-codesign`, rồi kiểm tra chữ ký.

Sau khi ký: SmartScreen cần thời gian (vài trăm lượt tải) để tích lũy danh tiếng, nhưng mạng công ty có thể duyệt ngay theo publisher.

## 5. Khi vẫn bị chặn

**Người phát hành (repo này):**
- Gửi file cho Microsoft là "Software developer", chọn *Incorrectly detected*: <https://www.microsoft.com/wdsi/filesubmission>. Thường mất vài ngày.
- Với các hãng khác: xem engine nào báo trên VirusTotal rồi gửi qua trang false-positive của hãng đó (Kaspersky, ESET, Bitdefender, Avast, Sophos, Trend Micro…). Gửi lại mỗi phiên bản mới cho tới khi có danh tiếng.

**Bộ phận IT của mạng bảo mật cao:**
- Kiểm tra file đúng là bản build từ repo này:
  ```bash
  gh attestation verify Hutaca-0.2.0-windows-x64-setup.exe --repo thanghuy/hutaca.ide.code
  sha256sum -c SHA256SUMS.txt
  ```
  ```powershell
  Get-AuthenticodeSignature .\hutaca.exe   # khi đã ký: Status = Valid
  Get-FileHash .\hutaca.exe -Algorithm SHA256
  ```
- Duyệt theo **publisher** (khi đã ký) hoặc theo **hash** từng phiên bản trong Defender for Endpoint (*Indicators → File hash → Allow*), AppLocker hoặc WDAC.
- Xem `hutaca-*-sbom.cdx.json` để rà danh sách thư viện.
- Hoặc tự build từ mã nguồn trong mạng nội bộ (`cargo build --release -p hutaca-ide`) và ký bằng chứng thư nội bộ của công ty.
- Mạng chặn GitHub: tải `netcoredbg-win64.zip` và `js-debug-dap-v*.tar.gz` ở máy khác, kiểm tra SHA-256, rồi cài offline:
  ```powershell
  scripts\install-debuggers.ps1 -From D:\hutaca-tools
  ```
  ```bash
  scripts/install-debuggers.sh --from ~/hutaca-tools
  ```

## 6. Việc nên làm tiếp

- [ ] Ký số bằng SignPath (mục 4): việc quan trọng nhất.
- [ ] Workspace Trust: chưa chạy `tsc`, language server, debugger trong `node_modules` của thư mục, chưa cho Run, cho tới khi người dùng tin cậy thư mục.
- [x] Bộ cài MSI bên cạnh Inno (`packaging/windows/hutaca.wxs`, build bằng wixl).
- [ ] Ký luôn `install-debuggers.ps1` (cho máy đặt PowerShell `AllSigned`) và trình gỡ cài đặt.
- [ ] Ghim GitHub Actions theo commit SHA; Dependabot giữ chúng mới.
- [ ] macOS: ký và notarize bằng Apple Developer ID (99 USD/năm) để Gatekeeper không chặn.

## Báo lỗ hổng

Gửi qua *Security → Report a vulnerability* của repo (chủ repo cần bật *Private vulnerability reporting* trong Settings → Security), đừng mở issue công khai.
