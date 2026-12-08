# vscode-oracle

Chạy chính mã nguồn VS Code để lấy "đáp án" cho các phần Hutaca port sang Rust. Test Rust không cần Node: dữ
liệu sinh ra được commit trong `crates/*/tests/fixtures/`.

Phiên bản VS Code được ghim trong `VSCODE_COMMIT`.

## Sinh lại dữ liệu

```bash
git clone --filter=blob:none https://github.com/microsoft/vscode.git ../vscode
git -C ../vscode checkout "$(cat VSCODE_COMMIT)"
npm install
node generate.mjs --vscode ../vscode
```

Rồi chạy `cargo test -p hutaca-text`. Khi đổi `VSCODE_COMMIT` (theo VS Code bản mới), sinh lại và xem diff của
file fixture: chỗ nào đổi là chỗ VS Code đổi hành vi.

## Cách làm

1. **Bundle mã nguồn VS Code** (`pieceTreeTextBufferBuilder.ts` và mọi thứ nó import) bằng esbuild, rồi gọi
   thẳng các lớp của VS Code trong Node.
2. **Biến test của VS Code thành dữ liệu** (`extract.mjs`): với mỗi test trong `pieceTreeTextBuffer.test.ts` dựng
   buffer từ chunk literal rồi chỉ `insert` / `delete` literal, lấy chunk, tuỳ chọn EOL và danh sách thao tác.
   Không đọc kết quả từ `assert` của test: kết quả lấy bằng cách chạy lại thao tác trên chính VS Code. Test ngẫu
   nhiên, snapshot, tìm kiếm thì bỏ qua (danh sách trong `skipped_tests` của file fixture); phần ngẫu nhiên được
   thay bằng mục 3 và fuzz bên Rust.
3. **Thao tác ngẫu nhiên có seed**: 36 kịch bản × 120 thao tác, với ký tự xuống dòng đủ kiểu (`\r\n` bị tách và
   ghép lại) và ký tự 1–4 byte UTF-8 (emoji là 2 đơn vị UTF-16). Có seed nên file chỉ đổi khi VS Code trả lời khác.
4. **Đối chiếu VS Code với chính văn bản**: mỗi câu trả lời (số dòng, nội dung dòng, đầu dòng, vị trí ↔ offset,
   đoạn văn bản) cũng được tính lại từ chuỗi thuần. Chỗ VS Code trả lời sai thì fixture giữ đáp án đúng và ghi
   câu trả lời của VS Code vào `vscode_bugs`.

Offset và cột trong fixture theo kiểu VS Code: đơn vị UTF-16, dòng và cột đếm từ 1. Test Rust đổi sang byte
UTF-8, đếm từ 0.

## Lỗi của VS Code tìm thấy (commit đang ghim)

- `getLineContent` sau khi xoá `"a\r"` khỏi `"a\r\nb"` trả `"\r"` cho dòng 1, đúng ra là `""`
  (test *centralized lineStarts with CRLF › delete CR in CRLF 2*).
- Bộ dựng buffer: file chỉ có một ký tự `\r` thành `"\r\r"`; chunk chỉ gồm `\r` ngay sau một chunk kết thúc
  bằng `\r` làm mất một `\r` (`["a", "\r", "\r", "b"]` thành `"a\rb"`). Hutaca giữ nguyên như trong file.
