---
name: flow
description: "Lệnh duy nhất để làm một việc từ đầu đến cuối theo quy trình BA → SPEC → DEV → TEST → QC → FIXBUG của Hutaca: /flow <mô tả việc>. Tự nhận biết tính năng hay bug, tự chạy tiếp việc đang dở, chạy hết các subagent ba, spec, dev, test, qc, fixbug (vòng QC FAIL → FIXBUG → TEST → QC) rồi commit, không dừng giữa chừng. Dùng khi người dùng gõ /flow hoặc nhờ làm việc 'theo flow', 'theo quy trình'."
user-invocable: true
argument-hint: "<mô tả tính năng hoặc bug>"
---
# /flow <mô tả> — một lệnh, chạy hết

Bạn là **người điều phối**. Người dùng chỉ gõ một lệnh; bạn tự chạy cả quy trình tới khi xong, **không dừng hỏi giữa chừng**. Mỗi bước giao cho đúng subagent bằng tool Agent (`subagent_type` = `ba`, `spec`, `dev`, `test`, `qc`, `fixbug`), chạy **tuần tự** (`run_in_background: false`), đọc kết quả rồi sang bước tiếp. Quy trình đầy đủ: [docs/WORKFLOW.md](../../../docs/WORKFLOW.md).

Subagent không thấy cuộc hội thoại này: prompt gửi cho mỗi agent phải tự đủ — `slug`, mô tả gốc nguyên văn của người dùng, và (với fixbug) danh sách mục cần sửa.

## 1. Tự nhận biết việc
Đọc mô tả rồi quyết định, không hỏi người dùng:
- **Việc đang dở**: mô tả trùng (hoặc gần trùng) tên một thư mục trong `docs/work/` mà `00-status.md` chưa ghi `PASS` → chạy tiếp từ bước sau bước cuối đã xong trong `00-status.md`.
- **Bug**: mô tả nói về hành vi sai, lỗi, crash, treo, "không chạy", "bị"… của thứ đã có → chạy **FIXBUG → TEST → QC** (FIXBUG tự ghi mô tả bug vào đầu `06-fixbug.md`).
- **Còn lại** (tính năng, thay đổi hành vi) → chạy đủ **BA → SPEC → DEV → TEST → QC**.
- Không có mô tả: báo một dòng cách dùng `/flow <mô tả>` rồi dừng.

## 2. Chuẩn bị (việc mới)
Đặt `slug` dạng `YYYYMMDD-ten-ngan-khong-dau`, tạo `docs/work/<slug>/00-status.md`:
```markdown
# <tên> · `<slug>` · <tính năng|bug>
Yêu cầu gốc: > …
| Bước | Vòng | Kết quả | Ghi chú |
|---|---|---|---|
```
Sau mỗi bước thêm một dòng, để lần `/flow` sau chạy tiếp được nếu bị ngắt.

## 3. Các bước
1. **BA** → `01-ba.md`. Câu hỏi mở (kể cả `[CHẶN]`): dùng giả định mặc định BA đề xuất và đi tiếp; ghi các giả định đó vào `00-status.md` để báo ở cuối.
2. **SPEC** → `02-spec.md`.
3. **DEV** → code + `03-dev.md`. DEV báo fmt/clippy/test chưa xanh: gọi `dev` thêm một lần kèm lỗi cụ thể; vẫn đỏ thì sang TEST.
4. **TEST** → `04-test.md`.
5. **QC** → `05-qc.md`, PASS/FAIL.
6. TEST KHÔNG ĐẠT hoặc QC FAIL → **FIXBUG** với mọi BUG-n và QC-n còn mở (bỏ mục *Gợi ý*) → quay lại **TEST → QC**.

## 4. Dừng
- QC PASS → bước 5.
- Tối đa **3 vòng** FIXBUG → TEST → QC. Hết 3 vòng vẫn FAIL: vẫn commit phần đã làm (message ghi `[QC FAIL]`), rồi báo các mục còn mở; gõ lại `/flow <slug>` sẽ chạy thêm vòng.
- Subagent lỗi hoặc không ra file kết quả: gọi lại bước đó một lần kèm lỗi; vẫn hỏng thì ghi vào `00-status.md`, commit phần đã có và báo.
- Chỉ dừng hỏi người dùng khi không thể đi tiếp an toàn: việc đòi xoá dữ liệu, đổi lịch sử git, hay đụng ngoài repo.

## 5. Kết thúc
1. Ghi dòng cuối `00-status.md` (`QC · PASS` hoặc `QC · FAIL`).
2. Commit trên nhánh làm việc hiện tại (không commit thẳng lên `main`): code, test, tài liệu và `docs/work/<slug>/`. Message: tóm tắt thay đổi + dòng `Flow: docs/work/<slug>`. Push nhánh làm việc. Không tạo pull request trừ khi người dùng bảo.
3. Báo người dùng ngắn gọn: đã làm gì (theo AC), kết quả test thật (passed/skipped), số vòng FIXBUG, các giả định đã tự chọn, việc còn phải thử tay, đường dẫn `docs/work/<slug>/`.
