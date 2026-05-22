# Lotus GPU Miner — Documentation

## File Index

| File | Description | Update Trigger |
|------|-------------|---------------|
| [CONSTITUTION.md](CONSTITUTION.md) | Project governance: documentation matrix, testing policy, workflow, code standards, review gates. | When governance, testing policy, or workflow rules change. |
| [CONTEXT_MAP.md](CONTEXT_MAP.md) | Bounded context map with ASCII dependency diagram, ownership, shared kernel types, cross-cutting concerns. | When a bounded context is added, removed, or its boundaries/relationships shift. |
| [SCHEMA.md](SCHEMA.md) | In-memory data type reference: all key structs, their fields, relationships, and default values. | When core data structures (Block, FoundShare, ConfigSettings, etc.) change. |
| [ADRs/](adrs/) | Architectural Decision Records documenting non-obvious, hard-to-reverse design decisions. | After making a decision meeting all three ADR criteria (§1.2 of Constitution). |
| [contexts/mining-backend/CONTEXT.md](contexts/mining-backend/CONTEXT.md) | GPU dispatch, OpenCL/Metal backends, Miner struct, share detection. | When mining backend module structure, API, or invariants change. |
| [contexts/stratum/CONTEXT.md](contexts/stratum/CONTEXT.md) | Stratum protocol: session lifecycle, job tracking, share submission. | When stratum protocol handling or session logic changes. |
| [contexts/rpc/CONTEXT.md](contexts/rpc/CONTEXT.md) | JSON-RPC client: work fetching, share submission, Lotus node communication. | When RPC endpoints, request format, or polling logic changes. |
| [contexts/settings/CONTEXT.md](contexts/settings/CONTEXT.md) | Configuration loading from file/CLI/env, validation, mode selection. | When config format, loading strategy, or validation rules change. |
| [contexts/hashing/CONTEXT.md](contexts/hashing/CONTEXT.md) | Lotus PoW hash algorithm (three-layer SHA-256), test vectors. | When the hashing algorithm or test vectors change. |
| [contexts/block/CONTEXT.md](contexts/block/CONTEXT.md) | Block structure, creation from raw hex, target parsing. | When block format, header size, or target encoding changes. |
| [contexts/logging/CONTEXT.md](contexts/logging/CONTEXT.md) | Custom logging system: severity, colors, log storage, GUI drain. | When log format, severity levels, or storage mechanism changes. |
| [contexts/gui/CONTEXT.md](contexts/gui/CONTEXT.md) | egui-based GUI: panels, settings persistence, ServerRef interaction. | When GUI layout, settings UI, or interaction model changes. |
| [contexts/cli/CONTEXT.md](contexts/cli/CONTEXT.md) | CLI entry point, server lifecycle. | When CLI startup, argument handling, or binary structure changes. |
| [contexts/kernels/CONTEXT.md](contexts/kernels/CONTEXT.md) | GPU compute shaders (OpenCL and Metal), kernel algorithm, output protocol. | When GPU kernel algorithm, output format, or kernel naming changes. |

## Usage

- **New contributors:** Start with CONTEXT_MAP.md for the big picture, then read the CONTEXT.md for your area of focus.
- **Making changes:** Consult CONSTITUTION.md §1.1 for the documentation update matrix. Always include documentation updates in your plan.
- **Design decisions:** Before making a non-obvious/costly decision, read the existing ADRs to understand past trade-offs.
- **Adding a feature:** Use the skills system (CONSTITUTION.md §4) — start with `/spec` then `/slice` then `/tdd`.
