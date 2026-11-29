> Manual sections: Chapter 6 (6.1–6.5) (pp. 122–128) | Back to [INDEX.md](./INDEX.md)

# Tracy Assist (Local AI Assistant)

Tracy Assist integrates local Large Language Models (LLMs) into the profiler UI to answer manual questions, inspect captured source code, analyze performance bottlenecks, and optionally search Wikipedia/web pages.

- Enable/disable in Global settings ([10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md#451-about-window--global-settings)).
- **Privacy & local-only policy**: Tracy Assist runs strictly against **local** OpenAI-compatible LLM servers (no cloud API keys).
- Verify answers independently—LLM outputs can still be wrong despite looking convincing.

---

## Quick Setup with `llama.cpp`

1. Install `llama.cpp` (e.g., via `https://llama.app/`).
2. Create `llama.ini`:

```ini
; Launch with: llama-server --models-preset llama.ini

[*]
version = 1
cache-type-k = q8_0
cache-type-v = q8_0

[bartowski/Qwen_Qwen3.6-35B-A3B-GGUF:Q4_K_M]
hf = bartowski/Qwen_Qwen3.6-35B-A3B-GGUF:Q4_K_M
parallel = 1
spec-default = true
spec-type = draft-mtp
chat-template-kwargs = {"preserve_thinking": true}
ctx-size = 100000

[nomic-ai/nomic-embed-text-v1.5-GGUF:Q4_K_M]
hf = nomic-ai/nomic-embed-text-v1.5-GGUF:Q4_K_M
embedding = true
parallel = 4
ctx-size = 8192
cache-ram = 0
```

*(For stronger capabilities if hardware allows, replace `bartowski/Qwen_Qwen3.6-35B-A3B-GGUF:Q4_K_M` with `unsloth/Qwen3.6-27B-MTP-GGUF:Q4_K_M`.)*

3. Run `llama-server --models-preset llama.ini` (first run downloads models; main model is 22+ GB).
4. Connect inside Tracy Assist settings.

---

## 6.1 Service Providers

- **`llama.cpp`** (`https://github.com/ggml-org/llama.cpp`): Recommended; fits available memory automatically and tracks latest features/models.
- **`llama-swap`** (`https://github.com/mostlygeek/llama-swap`): Wrapper over `llama.cpp` adding multi-model switching.
- **`LM Studio`** (`https://lmstudio.ai/`): Cross-platform GUI with built-in model downloader. Requires enabling *Developer -> "When applicable, separate reasoning_content and content in API responses"*.

---

## 6.2 Model Selection

Tracy Assist uses up to three models simultaneously (Tracy never auto-downloads models itself):

### 6.2.1 Chat Model
- Should support **reasoning** and **tool calling**; 4-bit quantization (`Q4_K_M`) is the typical quality/memory sweet spot.
- **MoE models** (e.g., `35B-A3B` = 35B total weights, 3B active per token) deliver large-model knowledge at small-model speed/VRAM.
- **Minimum recommended context size**: **100K tokens** (quantize KV cache to 8-bit `q8_0` if memory-constrained). Minimum entry baseline: recent Qwen 4B model.

### 6.2.2 Embedding Model
- Used for semantic search in the user manual: **`nomic-embed-text-1.5`**.
- Under `llama.cpp` / `llama-swap`, the embedding model name **must contain the substring `embed`** so Tracy detects it.

### 6.2.3 Fast Model
- Optional lightweight model for quick tasks like automatic call stack annotation (default uses the chat model with reasoning disabled).
- To reserve GPU VRAM for the chat model, keep the fast model in system RAM (`-ngl 0 -nkvo` in `llama.cpp`, or disable GPU offload & KV cache offload in LM Studio).

### 6.2.4 Practical Hardware Examples
- Dell XPS 13" (i7-1185G7 + iGPU): `Nanbeige4.1 3B`.
- Ryzen laptop (16 GB RAM + 4 GB Nvidia GPU): `Qwen3.5 35B-A3B` (`UD-Q2_K_XL`, ~8.75 GB weights, 0.75 GB active + ~1 GB scratch + ~1 GB 50K context fits active compute in 4 GB VRAM).
- **Rule of thumb**: model parameter count in billions ≈ GB needed at 8-bit; keep **active parameters + compute buffer + context** inside VRAM.

---

## 6.3 Usage & Controls

Chat window layout: **Control/Settings bar** (top), **Chat transcript** (middle), **Prompt input / Send / Stop** (bottom).

Settings options:
- **API**: LLM endpoint URL (preset dropdown fills URL only; capability detection happens live).
- **Chat model** / **Embeddings model** / **Fast model** (under *Advanced*).
- **Personality** (applies to new chats): *Assistant* (default), *Emotion*, *Annoyed* (sarcastic).
- **Internet access**: allows Wikipedia, Wiktionary, web search, and webpage fetch.
- **Annotate call stacks**: auto-summarizes viewed call stacks (requires Fast model).
- **Show summary**: displays short conversation topic after first question.
- **Chat suggestions**: proposes follow-up prompt (press `Enter` to accept).
- **Advanced**: *Fast model*, *Temperature*, *Show all thinking regions*, *Tool reply size limit*, *User agent*, *Google Search Engine & API Key* (falls back to Brave Search, then rate-limited DuckDuckGo).
- **Learn manual**: builds/caches semantic search index over the Tracy manual (invalidated when embeddings model or manual updates).

Additional UI behaviors:
- Context meter shows consumed context window (older data gets trimmed automatically as context fills).
- Click a **User** icon to rewind conversation to that turn; click an **Assistant** icon to regenerate from that turn.
- Preliminary replies ("I will check...") appear dimmed while final replies remain bright; shows model name and generation time.

---

## 6.4 Built-in Tools & 6.5 Attachments

**Tools invoked automatically by the model**:
1. *Wikipedia search* (requires Internet access)
2. *Dictionary* (Wiktionary; requires Internet access)
3. *Web search* (Google / Brave / DuckDuckGo; requires Internet access)
4. *Webpage retrieval* (requires Internet access)
5. *Manual search* (requires Embeddings model + *Learn manual*)
6. *Source file* (reads captured trace sources)
7. *Source search* (regex search across captured sources)
8. *Symbol disassembly* (assembly + profiling data)
9. *Symbol parents* (entry call stacks)
10. *Sampling statistics* (hottest functions)

**Profiler data attachments** (via **Tracy Assist** buttons in windows; click **View** to inspect):
- *Call stacks* (zones, samples, memory allocations)
- *Entry call stacks*
- *Crash call stacks* (auto-annotated with crash reason & thread)
- *Source code* (with optional sampling cost %)
- *Symbol assembly* (with instruction-level sampling costs)
- *Zone histogram*
