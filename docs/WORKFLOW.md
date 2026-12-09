# Quy trình làm việc: BA → SPEC → DEV → TEST → QC → FIXBUG

Mọi tính năng, thay đổi hành vi và bug của Hutaca đi qua sáu bước, mỗi bước là một subagent Claude Code trong [`.claude/agents/`](../.claude/agents/). Lệnh `/flow` ([`.claude/skills/flow/SKILL.md`](../.claude/skills/flow/SKILL.md)) chạy cả chuỗi.

```
           ┌──────────────────────────────────────────────┐
yêu cầu ─▶ BA ─▶ SPEC ─▶ DEV ─▶ TEST ─▶ QC ──PASS──▶ commit
                                 ▲        │
                                 │       FAIL (tối đa 3 vòng)
                                 │        ▼
bug ──────────────────────────▶ FIXBUG ◀──┘
```

| Bước | Agent | Làm gì | Ra | Sửa code? |
|---|---|---|---|---|
| BA | `ba` | User story, tiêu chí chấp nhận (AC-n) kiểm được, phạm vi, câu hỏi mở | `01-ba.md` | Không |
| SPEC | `spec` | Crate/file đổi, kiểu dữ liệu, `Action`, luồng nền, UI, kế hoạch test AC → test, việc T1…Tn | `02-spec.md` | Không |
| DEV | `dev` | Hiện thực spec + unit test, fmt/clippy/test xanh, cập nhật README/TASKS | code, `03-dev.md` | Có |
| TEST | `test` | Test cho mọi AC và trường hợp biên, chạy cả workspace, ghi BUG-n | test, `04-test.md` | Chỉ test |
| QC | `qc` | Duyệt diff theo BA/SPEC/kiến trúc/design system/bảo mật/3 OS/tài liệu, chạy lại lệnh, PASS/FAIL, ghi QC-n | `05-qc.md` | Không |
| FIXBUG | `fixbug` | Tái hiện bằng test đỏ → sửa gốc rễ → xanh | code, `06-fixbug.md` | Có |

Tất cả tài liệu của một việc nằm trong `docs/work/<YYYYMMDD-slug>/`, cùng `00-status.md` ghi tiến độ từng bước. Thư mục này được commit cùng code để sau này biết vì sao code như vậy. Vòng sau của TEST/QC/FIXBUG thêm mục `## Vòng k`, không xoá vòng trước.

## Dùng

Một lệnh duy nhất trong Claude Code, ở thư mục repo:

```
/flow Thanh tab cuộn ngang khi quá nhiều tab
/flow Ctrl+S trên Windows ghi CRLF thành LF
```

`/flow` tự nhận biết: tính năng thì chạy từ BA; bug thì chạy FIXBUG → TEST → QC; tên một việc đang dở trong `docs/work/` thì chạy tiếp từ bước còn thiếu. Lệnh chạy một mạch tới khi QC PASS (hoặc hết 3 vòng sửa), tự chọn giả định mặc định cho câu hỏi mở thay vì dừng hỏi, rồi commit và báo kết quả kèm các giả định đã chọn.

## Cổng chất lượng

Giống CI ([`.github/workflows/ci.yml`](../.github/workflows/ci.yml)); DEV, TEST, QC, FIXBUG đều phải chạy:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

Test với công cụ thật bật bằng `HUTACA_LIST_TESTS=1` và `HUTACA_DEBUG_TESTS=1` (cần `dotnet`, Node, netcoredbg, js-debug: `scripts/install-debuggers.sh`); thiếu công cụ thì test tự bỏ qua và báo cáo phải ghi rõ.

QC **PASS** khi không còn mục *Chặn* (sai AC, test đỏ, fmt/clippy lỗi, panic hay treo UI, lỗi bảo mật, hỏng trên một hệ điều hành) và không quá 2 mục *Nên sửa*. Không ai được `#[ignore]` test hay nới test để qua cổng.

## Quy tắc chung

- Kiến trúc theo [ARCHITECTURE.md](ARCHITECTURE.md): logic thuần ở `core`/`text` có unit test, `app` chỉ vẽ và áp `Action`, việc nặng ở luồng nền.
- Giao diện theo [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md); chữ trên UI bằng tiếng Anh; tài liệu bằng tiếng Việt.
- Linux, macOS, Windows như nhau.
- Thay đổi người dùng thấy được thì cập nhật README (Tính năng, Phím tắt) và [TASKS.md](TASKS.md).
