> Manual sections: 5.10–5.12, 5.16–5.20, 5.22 (pp. 108–121) | Back to [INDEX.md](./INDEX.md)

# GUI Analysis: Memory, Call Stacks, Source/Assembly, Locks & CPU

## 5.10 Memory Window

Inspects tracked allocations ([04-markup-core.md](./04-markup-core.md#39-memory-profiling)); select pool via **Memory pool** dropdown. Top bar shows total allocations, active allocations, current usage, and **memory span** (`max_addr - min_addr` in use).

Common columns across lists:
- **Address** (+ offset if interior): left-click -> [Memory allocation information](#512-memory-allocation-information-window); middle-click -> zoom timeline to allocation lifetime.
- **Size**, **appeared at** (left-click centers timeline at alloc), **duration** (left-click centers at free; green if still active), **thread** (`alloc / free`), **zone alloc**, **zone free** (yellow if same as alloc zone; green `active` if unfreed), and **alloc / free call stack** buttons.

Panes:
- **5.10.1 Allocations**: search all historical allocations matching an address.
- **5.10.2 Active allocations**: currently live allocations (or memory leaks after process exit).
- **5.10.3 Memory map**: visual address space (green = active, red = freed; brightness = recency) for diagnosing fragmentation.
- **5.10.4 Bottom-up call stack tree** & **5.10.5 Top-down call stack tree**: requires call stack capture (`TracyAllocS`). Yellow = inclusive (children), Cyan = exclusive (in node); displays bytes and allocation count. Supports *Group by function name*, *Only active allocations*, and *Only inactive allocations* (combine with *Limit range* to spot short-lived allocation churn). Right-click function -> [Allocations list](#511-allocations-list-window); right-click file -> Source view; hold `Ctrl` for truncated counts tooltip.
- **5.10.6 Looking back at memory history**: enable **Limits** to inspect memory state within a historical time range.

### 5.11 Allocations List & 5.12 Memory Allocation Info
- **Allocations list**: shows allocations belonging to a selected call stack tree node.
- **Allocation info**: shows address, size, alloc/free times, threads, zones, and **Zoom to allocation**.

---

## 5.16 Call Stack Window

Shows frames (function, source file:line, originating module/image; red = kernel).
- Left-click name/location -> copy; right-click location -> [Source view](#517-source-view-window).
- Inlined frames appear with `inline` instead of a frame number.
- **Crash** red label: click to center timeline on crash.
- **Wait stack** blue label: hover for wait duration, reason, and status.
- **Frame at** modes: *Source code*, *Entry point*, *Return address*, *Symbol address*.
- Unresolved frames display dimmed `[ntdll.dll]` / `[unknown]` / `[kernel]`.
- *External* shows hidden system library frames (dimmed); *Short images* trims paths; *Entry stacks* opens [5.18](#518-stacks-windows); *Copy to clipboard*; *Tracy Assist* / *Summary* (auto-annotate via *Annotate call stacks*).

### 5.16.1 Reading Call Stacks

Call stacks record **function return addresses**, not direct call sites. Tail-call optimizations (e.g., `Application::Run()` returning directly into `std::unique_ptr::reset()`) and linker **Identical Code Folding (ICF)** (merging identical machine code functions like empty/zeroing constructors) can make call stacks look non-obvious without checking disassembly.

---

## 5.17 Source View Window

### 5.17.1 Source File View

Highlights target source line and scrollbar marker; includes copy-to-clipboard.

**Source file search order**:
1. **Server side** (cached into trace).
2. **Client side** (cached into trace — works over SSH/remote targets).
3. **Local disk** at view time (not cached; configurable via path substitution rules in [12-gui-statistics-and-comparison.md](./12-gui-statistics-and-comparison.md#513-trace-information-window)).

> [!IMPORTANT]
> Tracy checks file modification timestamps against the executable image timestamp (or capture time) so newer modified source files are not mistakenly displayed. Even so, verify your local source matches the profiled build.

### 5.17.2 Symbol View

Available when inspecting a symbol context (from call stack / sampling). Header shows symbol name, contributing inline functions list, sample count, *Entry stacks*, and **Mode** selector (*Source*, *Assembly*, *Both*). *(Assembly requires machine code ≤ 128 KB and successful Capstone disassembly.)*

#### 5.17.2.1 Source Mode
Select any source file contributing to the symbol. Lines show `@<count>` of generated assembly instructions. Toggle **Propagate inlines** (`X` key) to roll inlined child costs up to parent call lines (costs appear in multiple local stack levels, so totals can exceed 100%).

#### 5.17.2.2 Assembly Mode
- **Relative address**: offset from symbol start; left-click address/offset to set `0`-based `[line]` numbering (correlates with `llvm-mca`; right-click to clear).
- **Source locations**: color-coded `file:line` per instruction (left-click focuses source; hover shows **Local call stack** of inline calls; right-click navigates any inline frame).
- **Raw code**: interwoven raw instruction bytes.
- **Jumps**: arrow arcs within symbol (`->` prefix for local jump targets, small outgoing arrows for external calls/jumps/returns; right-click jump arrow to navigate or *Save jump range* for `llvm-mca`).
- **Exploring microarchitecture (x86/x64)**: hover instructions for [AR19] (`uops.info`) theoretical *Throughput*, *Latency*, *µops*, and execution *Ports* (e.g., `2*p0+1*p015`). Select target CPU via `µarch` dropdown (green = matches captured CPU, red = different CPU, click red icon to reset). Click **Save** to export disassembly for `llvm-mca`.
- **Instruction dependencies**: left-click an instruction (white) to highlight register dependencies (red, up to 64 instructions away; right-click to cancel):
  - **Green**: register read (dependent *after* target).
  - **Red**: register written (dependency *before* target).
  - **Yellow**: register read and modified.
  - **Grey**: overwritten / already available (stops chain).

#### 5.17.2.3 Combined Mode (`Both`)
Hovering or left-clicking a source line highlights/focuses corresponding assembly blocks (click the same source line repeatedly to cycle across split instruction blocks).

#### 5.17.2.4 Instruction Pointer Cost Statistics
Heat-mapped sample percentages (dark red -> bright yellow) in the left margin & scrollbar:
- **Child calls** (`Z` key hold): include called functions (dropdown shows `% Calls` and `% Total` distribution).
- **Group selection**: left-click percentage, `Ctrl`+click to add, `Shift`+click for range, right-click to clear (summary at bottom).
- **Middle-click** assembly instruction % -> open Entry call stacks ([5.18](#518-stacks-windows)).
- **Function** filter / **Limit range** (shared with Statistics).

#### 5.17.2.5 Inspecting Hardware Samples
When hardware PMU counters exist ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md#3186-hardware-sampling)):
- **Cost** selector: *Sample count*, *Cycles*, *Branch impact* ($\sqrt{\text{\#branches} \times \text{\#misses}}$), *Cache impact* ($\sqrt{\text{\#refs} \times \text{\#misses}}$), *Retirements*, *Branches taken*, *Branch miss*, *Cache access*, *Cache miss*.
- **HW** toggle adds three color-coded columns (green = good, red = pipeline stall): IPC, branch data, cache data.
- **Impact** toggle switches branch/cache columns between impact scores and isolated raw miss ratios (always cross-check raw ratios against sample counts—10/10 misses is 100% yet trivial vs. 1000/2000).

---

## 5.18 Stacks Windows

- **Sample entry stacks**: paths leading to a symbol (*Was reached*, *Was reached, recursive*, *Was executing*).
- **Wait stacks**: paths where threads slept (has independent *External* toggle).
- Display modes: **List**, **Bottom-up tree**, **Top-down tree**, plus **Group by function name** (collapses instruction-level granularity to function names).

---

## 5.19 Deadlock Detection & 5.20 Lock Information Window

- **Deadlock detection**: builds a wait-for graph over instrumented locks (including single-thread shared->exclusive upgrade self-deadlocks). Flags cycles in the notification area and timeline; click icon for Trace info cycle focus controls. *(Uninstrumented locks cannot be detected.)*
- **Lock info**: shows wait/obtain/release event counts, announce/termination timestamps, and lock lifetime.

---

## 5.22 CPU Data Window

Process/thread table (requires context switch capture): PID, expandable TIDs, **running time** (can exceed 100% across multiple threads), **slices** (scheduled runs), and **core jumps** (CPU core migrations). Profiled app is highlighted **green**; instrumented threads are **yellow**.
