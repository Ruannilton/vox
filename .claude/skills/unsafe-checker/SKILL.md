---
name: unsafe-checker
description: "CRITICAL: Use for unsafe Rust code review and FFI. Triggers on: unsafe, raw pointer, FFI, extern, transmute, *mut, *const, union, #[repr(C)], libc, std::ffi, MaybeUninit, NonNull, SAFETY comment, soundness, undefined behavior, UB, safe wrapper, memory layout, bindgen, cbindgen, CString, CStr, 安全抽象, 裸指针, 外部函数接口, 内存布局, 不安全代码, FFI 绑定, 未定义行为"
globs: ["**/*.rs"]
allowed-tools: ["Read", "Grep", "Glob"]
---

Leia e siga integralmente `.agents/skills/unsafe-checker/SKILL.md`, a partir da raiz do repositório. Os caminhos relativos citados lá partem da pasta daquele arquivo.

Arquivo gerado por `tools/agent_sync/sync_skills.py`; edite apenas o original.
