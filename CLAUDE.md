# Hutaca IDE

IDE Rust (egui) để chạy và debug web (Angular/React) và C#. Kiến trúc: `docs/ARCHITECTURE.md`. Design system: `docs/DESIGN_SYSTEM.md`. Việc đã làm / sẽ làm: `docs/TASKS.md`.

## Quy trình làm việc

Tính năng, thay đổi hành vi và bug đi theo flow **BA → SPEC → DEV → TEST → QC → FIXBUG** (`docs/WORKFLOW.md`), mỗi bước là một subagent trong `.claude/agents/` (`ba`, `spec`, `dev`, `test`, `qc`, `fixbug`). Chỉ cần một lệnh `/flow <mô tả việc>`: tự nhận biết tính năng hay bug, chạy hết các bước rồi commit. Tài liệu của mỗi việc ở `docs/work/<YYYYMMDD-slug>/`. Sửa vặt (typo, một dòng tài liệu) không cần flow.

## Lệnh

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo run -p hutaca-ide -- examples/onetech
```

Linux cần `libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev` để build crate `app`.
