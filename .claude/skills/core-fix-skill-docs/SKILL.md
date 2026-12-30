---
name: core-fix-skill-docs
description: "Internal maintenance support for checking and fixing generated Rust skill documentation references. Use only when explicitly invoked by /fix-skill-docs."
disable-model-invocation: true
argument-hint: "[crate_name] [--check-only]"
context: fork
agent: general-purpose
---

Leia e siga integralmente `.agents/skills/core-fix-skill-docs/SKILL.md`, a partir da raiz do repositório. Os caminhos relativos citados lá partem da pasta daquele arquivo.

Arquivo gerado por `tools/agent_sync/sync_skills.py`; edite apenas o original.
