# AGENTS.md — Scalable Modular Rust Protocol (Low-VRAM / Local LLM)

## 1. Architectural Principles (KISS + SOLID + Clean Architecture)
- **KISS First:** Keep designs direct and concrete. Do not introduce extra layers, traits, generics, or indirection unless there is a concrete boundary, test seam, or multiple real implementations.
- **SOLID Boundaries:**
  - **SRP:** Each module has one clear responsibility and stays between **15 and 300 lines** (target: 80–220).
  - **DIP & Clean Layers:** Keep `domain` pure (no I/O, network, UI, or framework crates). Define boundaries via `contracts` / `ports`. Put I/O, rendering, persistence, and external APIs in `adapters`.
  - **ISP:** Split large traits into small, cohesive traits so modules only depend on what they use.
  - **LSP:** Implementations must honor contract invariants and error semantics.
- **Scale Rule (Small to Large):**
  - Small projects: `src/contracts.rs` is enough.
  - Medium/large projects: organize by domain/bounded context with domain contracts (e.g., `src/domain/<ctx>/`, `src/contracts/<ctx>.rs`, `src/app/<ctx>/`, `src/adapters/<impl>.rs`). Never create cyclic dependencies across domains.

## 2. File & Context Budget (Local Hardware Guardrail)
- **Hard Line Cap:** Every `.rs` file MUST be **15–300 lines**. If a change pushes a file past 250 lines, split into focused submodules first.
- **Context Discipline:** Before editing a file, read ONLY:
  1. Relevant contract file(s) (`src/contracts.rs` or `src/contracts/<ctx>.rs`)
  2. The target `.rs` file (and at most 1 direct neighbor if needed for signatures)
  Do NOT scan or load unrelated crates/modules wholesale.
- **Complete File Output:** When writing or updating a file under 300 lines, output the full, valid file. NEVER use `// ... rest of code`, `// TODO`, or omitted blocks.

## 3. Mandatory Execution Loop
1. **Check Architecture & Contract:** Verify layer direction and contract types first. If a new public interface or type is required, update the contract first before editing consumers.
2. **Edit One Scope at a Time:** Modify one module per step with minimal, scoped diffs. Do not refactor unrelated working code.
3. **Verify:** Run `cargo check --message-format=short` after edits (and `cargo test -p <crate> <module>` when touching domain logic).
4. **Circuit Breaker:** If the same compiler or borrow/type error persists after **2 fix attempts**, STOP and report the exact conflict and affected files instead of guessing.

## 4. Rust & Error Rules
- Use explicit typed errors (`thiserror` or domain error enums in contracts). Avoid `.unwrap()` and `.expect()` in non-test production code.
- Keep warnings at zero (fix unused imports/variables/dead code in touched files).
