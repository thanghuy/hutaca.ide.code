---
name: flow
description: "Chạy quy trình làm việc BA → SPEC → DEV → TEST → QC → FIXBUG của Hutaca bằng các subagent ba, spec, dev, test, qc, fixbug, với vòng lặp QC FAIL → FIXBUG → TEST → QC. Dùng khi người dùng gõ /flow, hoặc nhờ làm một tính năng/thay đổi/sửa bug 'theo flow', 'theo quy trình'."
user-invocable: true
argument-hint: "<yêu cầu> | bug <mô tả> | from=<ba|spec|dev|test|qc|fixbug> <slug> | status <slug>"
---
# /flow — quy trình BA → SPEC → DEV → TEST → QC → FIXBUG

Bạn là **người điều phối**. Bạn không tự viết tài liệu BA/spec hay code: mỗi bước giao cho đúng subagent bằng tool Agent (`subagent_type` = `ba`, `spec`, `dev`, `test`, `qc`, `fixbug`), chạy **tuần tự** (`run_in_background: false`), đọc kết quả, rồi quyết định bước tiếp. Quy trình đầy đủ: [docs/WORKFLOW.md](../../../docs/WORKFLOW.md).

Subagent không thấy cuộc hội thoại này: prompt gửi cho mỗi agent phải tự đủ — `slug`, yêu cầu gốc nguyên văn của người dùng, câu trả lời của người dùng cho câu hỏi mở, và (với fixbug) danh sách mục cần sửa.

## Chế độ (theo đối số)
- `/flow <yêu cầu>`: chạy từ BA.
- `/flow bug <mô tả>`: bug người dùng báo → FIXBUG → TEST → QC (không qua BA/SPEC/DEV).
- `/flow from=<bước> <slug>`: chạy tiếp từ bước đó với thư mục work đã có.
- `/flow status <slug>`: đọc `docs/work/<slug>/00-status.md` và báo lại, không chạy gì.

## Chuẩn bị
1. Đặt `slug` dạng `YYYYMMDD-ten-ngan-khong-dau` (ví dụ `20261209-tab-scroll`), tạo `docs/work/<slug>/`.
2. Tạo `00-status.md`:
   ```markdown
   # <tên> · `<slug>`
   Yêu cầu gốc: > …
   | Bước | Vòng | Kết quả | Ghi chú |
   |---|---|---|---|
   ```
   Sau mỗi bước thêm một dòng.

## Các bước
1. **BA** → `01-ba.md`. Nếu có câu hỏi `[CHẶN]`: hỏi người dùng (AskUserQuestion, mỗi câu kèm giả định mặc định làm lựa chọn đầu) rồi gọi lại `ba` với câu trả lời. Câu hỏi không chặn: đi tiếp với giả định mặc định.
2. **SPEC** → `02-spec.md`. Nếu thay đổi lớn (thêm dependency, đổi kiến trúc, đụng nhiều crate), tóm tắt thiết kế cho người dùng trước khi sang DEV và đi tiếp trừ khi họ phản đối.
3. **DEV** → code + `03-dev.md`. Nếu DEV báo fmt/clippy/test chưa xanh: gọi `dev` thêm một lần với lỗi cụ thể; vẫn đỏ thì sang TEST (TEST sẽ ghi bug).
4. **TEST** → test + `04-test.md`.
5. **QC** → `05-qc.md`, phán quyết PASS/FAIL.
6. **FIXBUG** (khi TEST KHÔNG ĐẠT hoặc QC FAIL) → `06-fixbug.md`, gửi kèm danh sách BUG-n/QC-n còn mở (bỏ mục *Gợi ý*). Sau đó quay lại **TEST → QC**.

TEST KHÔNG ĐẠT thì vẫn chạy QC rồi mới FIXBUG một lần cho cả BUG-n và QC-n (đỡ một vòng).

## Vòng lặp và dừng
- Tối đa **3 vòng** FIXBUG → TEST → QC. Hết 3 vòng vẫn FAIL: dừng, báo người dùng các mục còn mở và đề xuất (sửa tay, đổi phạm vi, hay chạy thêm `/flow from=fixbug <slug>`).
- Subagent trả về lỗi hoặc thiếu file kết quả: gọi lại đúng bước một lần, kèm lỗi; vẫn hỏng thì dừng và báo.

## Kết thúc (QC PASS)
1. Cập nhật `00-status.md` dòng cuối: `QC · PASS`.
2. Commit trên nhánh làm việc hiện tại (không đẩy lên `main`): code, test, tài liệu, và `docs/work/<slug>/`. Message: `<tóm tắt thay đổi>` + dòng `Flow: docs/work/<slug>`. Push nếu môi trường yêu cầu push nhánh làm việc. Không tạo pull request trừ khi người dùng bảo.
3. Báo người dùng ngắn gọn: đã làm gì (theo AC), kết quả test thật (số passed/skipped), số vòng FIXBUG, việc còn phải thử tay (nếu có), đường dẫn `docs/work/<slug>/`.
