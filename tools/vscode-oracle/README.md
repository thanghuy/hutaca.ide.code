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

Lệnh trên sinh bốn file: `piece_tree.json` (M1), `text_model.json` (M2, từ `text-model.mjs`), `decorations.json`
(M4, từ `decorations.mjs`; chỉ sinh lại phần này: `node decorations.mjs --vscode ../vscode`) và `cursor.json`
(M3, từ `cursor.mjs`, cùng bảng ngắt grapheme `crates/text/src/cursor/grapheme_table.rs`). Phần cursor chạy
editor của VS Code trong Chromium headless: cần Playwright và Chromium (`npx playwright install chromium` nếu máy
chưa có); chỉ sinh lại phần này: `node cursor.mjs --vscode ../vscode`. Rồi chạy
`cargo test -p hutaca-text`. Khi đổi `VSCODE_COMMIT` (theo VS Code bản mới), sinh lại và xem diff của
file fixture: chỗ nào đổi là chỗ VS Code đổi hành vi.

## Cách làm

### Piece tree (`generate.mjs`, fixture `piece_tree.json`)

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

### Nhóm edit và undo/redo (`text-model.mjs`, fixture `text_model.json`)

1. **Chạy chính test của VS Code, không đọc mã**: bundle `editableTextModel.test.ts`,
   `editableTextModelAuto.test.ts`, `textChange.test.ts` với `suite` / `test` giả, và thay module helper bằng
   hàm ghi lại: mỗi lần test gọi `testApplyEditsWithSyncedModels(...)` hay `compressConsecutiveTextChanges(...)`
   thì input được ghi lại. Test dựng trên `assertSyncedModels` (sự kiện lồng nhau) thì bỏ qua; các test gọi
   model trực tiếp (chồng lấn, bỏ `\r` cuối trong file CRLF) được port tay trong `crates/text/tests/text_model.rs`.
2. **Phát lại trên `TextModel` thật của VS Code** (`createTextModel` của bộ test, có undo service): kết quả, các
   `TextChange`, áp nghịch đảo phải về văn bản gốc.
3. **Ngẫu nhiên có seed**: 80 nhóm edit (có chạm nhau, chèn cùng chỗ, `\r` cuối, chồng lấn), 120 cặp nhóm để gộp
   (có ký tự nhiều byte), 40 chuỗi × 60 bước: push, đóng bước, mở lại, undo, redo, đổi EOL; mỗi bước ghi văn bản,
   EOL, `versionId`, `alternativeVersionId`, `canUndo`, `canRedo`.
4. **Đối chiếu với chuỗi thuần** như M1: nhóm edit được tính lại trên chuỗi; mỗi bước undo được ghi văn bản trước
   và sau nên undo/redo nào cũng được kiểm. Bản ghim hiện tại: không có chỗ nào VS Code trả lời khác.

### Cursor và lệnh soạn thảo (`cursor.mjs`, fixture `cursor.json`)

1. **Editor thật của VS Code**: `TextModel`, `ViewModel` và `TestCodeEditor` mà bộ test cursor của VS Code dùng,
   bundle cho trình duyệt (editor cần DOM) và chạy trong Chromium headless qua Playwright. `assert`, `util` của
   Node lấy từ npm.
2. **Ngẫu nhiên có seed**: 160 kịch bản × 40 lệnh di chuyển (mũi tên, Home/End, từ, click, Alt+click, thêm cursor
   trên/dưới, chọn hết, chọn dòng; có ký tự rộng, tổ hợp dấu, emoji nhiều code point, tab) và 300 kịch bản × 40
   bước soạn thảo xen di chuyển: gõ (có ngoặc, nháy, Enter, tab, emoji), Tab, Shift+Tab, Backspace, Delete, xoá
   theo từ, dán (một dòng, nhiều dòng, mỗi cursor một đoạn), cắt, undo, redo. Tuỳ chọn editor phần lớn là mặc
   định, đôi khi đổi một hai cái (`autoClosingBrackets`, `autoIndent`, `useTabStops`, ...). Sau mỗi bước ghi văn
   bản (khi đổi) và mọi selection.
3. **Ngôn ngữ**: plain text (ngoặc `()[]{}` tự đóng, cặp bao mặc định) cho hai nhóm trên; thêm 320 kịch bản
   TypeScript và 160 Python × 40 bước, cùng 23 kịch bản viết tay, với chính `language-configuration.json` mà VS
   Code kèm theo (`extensions/typescript-basics`, `extensions/python`). Trang đăng ký ngôn ngữ và cấu hình vào
   editor (đổi regex như `extractValidConfig`); cấu hình được nhúng nguyên vào `cursor.json` (mục `languages`)
   để test Rust đọc bằng `LanguageConfig::from_json`. Chưa có tokenizer (TextMate), như trong test của VS Code:
   `notIn` không có tác dụng, mọi ký tự đều là code.
4. **Đối chiếu với chính văn bản**: selection nào nằm ngoài văn bản hay giữa cặp surrogate thì ghi vào
   `vscode_bugs`. Bản ghim hiện tại: không có.

### Decoration (`decorations.mjs`, fixture `decorations.json`)

1. **`TextModel` thật của VS Code** (`createTextModel` của bộ test), chạy trong Node như phần M2.
2. **Ngẫu nhiên có seed**: 280 kịch bản × tối đa 50 bước: `deltaDecorations` (owner 0–2, lấy lại id cũ, id đã
   mất, đủ bốn stickiness, `collapseOnReplaceEdit`), `changeDecoration`, `removeAllDecorationsWithOwnerId`,
   `pushEditOperations` (nhiều chỗ, có `forceMoveMarkers`), đóng bước undo, undo, redo, `pushEOL`. Sau mỗi bước ghi
   văn bản (khi đổi), mọi decoration (id, đầu, cuối), kết quả `getDecorationsInRange` và `getLinesDecorations`.
   Id là bộ đếm của chính model: Rust phải cấp đúng các id đó.
3. **Hai chỗ VS Code không biểu diễn được bằng UTF-8**:
   - Một lần thay thế có thể để đầu decoration ở giữa cặp surrogate của văn bản mới (VS Code giữ offset UTF-16
     trong đoạn bị thay). Rust làm tròn xuống, như `validatePosition` của VS Code, còn VS Code đi tiếp từ offset
     lẻ. Kịch bản dừng trước bước có thể gây ra điều đó (kể cả undo đưa lại); edit sinh ra chỉ chèn emoji, không
     thay đoạn khác bằng emoji. Bản ghim hiện tại: 77 kịch bản dừng sớm.
   - Sau khi đổi EOL, VS Code giữ dòng/cột cũ của decoration (`_onAfterEOLChange`): một decoration nằm giữa
     `\r` và `\n` hiện ở cuối dòng, nhưng offset lại trỏ qua `\n` và edit sau dời nó từ đó. Rust đặt nó ở chỗ VS
     Code hiển thị; oracle dời decoration của VS Code về đó (`realigned` trong fixture, 9 lần).
4. Offset giữa `\r` và `\n` (một edit có thể để lại) VS Code giữ nguyên trong cây nhưng trả về vị trí trước `\r`;
   Rust cũng vậy.

### Diff (`diff.mjs`, fixture `diff.json`; `crates/text/tests/fixtures/diffing`)

1. **Fixture của chính VS Code**: 58 thư mục chép nguyên từ `src/vs/editor/test/node/diffing/fixtures` (giấy
   phép MIT): hai file và `advanced.expected.diff.json`, kết quả `DefaultLinesDiffComputer` với
   `computeMoves`, không giới hạn thời gian, `ignoreTrimWhitespace` khi tên thư mục có `trimws`. Test Rust in
   kết quả theo đúng định dạng của test VS Code (kể cả hậu tố `EOL`) rồi so.
2. **Ngẫu nhiên có seed**: 518 cặp văn bản (vài trường hợp biên, 500 cặp nhỏ, 4 cặp trên 1700 dòng để chạy
   Myers, một số dòng dài để lát cắt ký tự vượt 500). Văn bản thứ hai sinh từ thứ nhất: xoá, chèn, sửa ký tự,
   đổi thụt lề, chuyển khối (có khi sửa một dòng trong khối). `ignoreTrimWhitespace` và `extendToSubwords` đổi
   ngẫu nhiên.
3. **VS Code không phải lúc nào cũng đúng**: ở 3 cặp, áp các inner change của VS Code lên văn bản đầu không ra
   văn bản sau (heuristic gộp theo từ và gộp đoạn khớp ngắn nối hai thay đổi qua phần chữ khác nhau). Rust làm
   y hệt; fixture ghi `rebuilds` và test chỉ đòi dựng lại đúng văn bản ở các cặp VS Code dựng lại đúng.
4. Văn bản chỉ dùng ký tự BMP: diff ký tự của VS Code chạy trên đơn vị UTF-16 và có thể cắt đôi cặp surrogate,
   còn API Rust trả cột byte (cột cắt giữa ký tự được làm tròn ra mép ký tự).

### Tìm kiếm (`search.mjs`, fixture `search.json`)

1. **`TextModel` thật của VS Code**: `findMatches`, `findNextMatch`, `findPreviousMatch`, đúng các hàm khung Find
   gọi.
2. **Ngẫu nhiên có seed**: 200 văn bản (LF hoặc CRLF, có `é`, `中`, emoji) × 30 truy vấn: chuỗi thường (lấy từ
   văn bản, đổi hoa thường, hoặc tự đặt), regex trong một danh sách (nhóm, nhóm có tên và `\k<n>`, neo `^`/`$`,
   lookaround, `\b`, `\n`, khớp rỗng, `\p{L}`, `\u{1F600}`, regex sai cú pháp), phân biệt hoa thường, nguyên
   từ (bộ phân cách mặc định), lấy nhóm, vùng tìm, giới hạn kết quả, vị trí bắt đầu cho next/previous.
3. **Hai đường tìm của VS Code**: với chuỗi thường một dòng, `TextModel.findNextMatch` tìm theo cách riêng (từ vị
   trí bắt đầu như thể đó là đầu dòng, rồi từ đầu file tới hết dòng đó), khác `TextModelSearch.findNextMatch` khi
   tìm nguyên từ bắt đầu giữa một từ. Rust làm theo model; oracle hay đặt vị trí bắt đầu đúng chỗ lấy chuỗi để
   phủ trường hợp này.
4. Regex chạy với cờ `u` như VS Code: `JsRegex` đọc mẫu theo cú pháp đó (`\u{...}`, `\p{...}`, ngoặc lẻ và
   escape lạ là lỗi, khi đó không tìm thấy gì).

Code test của VS Code import `sinon` nhưng không gọi tới: bundle thay bằng module rỗng.

Offset và cột trong fixture theo kiểu VS Code: đơn vị UTF-16, dòng và cột đếm từ 1. Test Rust đổi sang byte
UTF-8, đếm từ 0.

## Lỗi của VS Code tìm thấy (commit đang ghim)

- `getLineContent` sau khi xoá `"a\r"` khỏi `"a\r\nb"` trả `"\r"` cho dòng 1, đúng ra là `""`
  (test *centralized lineStarts with CRLF › delete CR in CRLF 2*).
- Bộ dựng buffer: file chỉ có một ký tự `\r` thành `"\r\r"`; chunk chỉ gồm `\r` ngay sau một chunk kết thúc
  bằng `\r` làm mất một `\r` (`["a", "\r", "\r", "b"]` thành `"a\rb"`). Hutaca giữ nguyên như trong file.
