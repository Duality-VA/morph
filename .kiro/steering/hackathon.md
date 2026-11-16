---
inclusion: always
---

# Kiroween 2026 submission constraints

Deadline: **2026-12-04, 2:00 PM Pacific**. Category entered: **Frankenstein** — a Rust core, an Iced UI, and an embedded Lua runtime stitched into one application.

Judging weighs potential impact, technological implementation, design, innovation, and presentation.

## Non-negotiable requirements

1. **Public GitHub repository.** Judging accepts GitHub only; GitLab and BitBucket are explicitly disallowed. The current `origin` is a Bitbucket SSH remote, so a GitHub remote must exist and hold the judged code.
2. **`/.kiro` at the repository root**, tracked, with specs, hooks, and steering visible. Gitignoring it can disqualify the entry.
3. **Open-source licence visible in the GitHub About panel.** MIT already exists in `LICENSE`; the repository must actually be public and the licence detected.
4. **Run instructions that work from a clean checkout.** A judge must be able to build and launch the app.
5. **Demo video under three minutes**, public on YouTube, showing the app working end to end — no third-party trademarks or copyrighted music.
6. **Text description** plus a **Kiro usage write-up** covering, honestly: Kiro surfaces used (IDE/CLI/Web/Crew), custom agents, hooks, spec-driven development, steering strategy, MCP, property-based testing, and powers.
7. **New work only.** Everything must be built between 2026-10-30 and 2026-12-04. History here starts 2026-11-16, which complies; do not import older code without disclosing it.

## Bonus prizes worth pursuing

| Prize | Requirement |
|---|---|
| Best Demo | No extra work; all eligible submissions are judged. Make the three minutes excellent. |
| Bonus Blog Prize | A public third-party blog post about Kiro and this project |
| Social Blitz | A public post beginning with `#KiroweenHackathon26` |
| Best Student Project | Only if every team member is a student, with proof of enrolment |

## What judges must be able to see in the repository

- Specs that visibly drove implementation (`.kiro/specs/`, `docs/specs/`)
- Hooks that automate real workflows rather than decoration
- Steering that encodes rules the code actually follows
- Property-based tests that caught something unit tests missed

## Claims policy

Never claim a feature works, a test passes, or a demo is recorded unless it was observed. Judges build and run the submission.
