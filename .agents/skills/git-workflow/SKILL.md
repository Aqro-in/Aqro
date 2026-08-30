---
name: git-workflow
description: Guides conventional commit formatting, interactive rebase, and clean branching strategies.
trigger_conditions: ["git commit", "prepare release", "resolve merge conflict"]
tags: ["git", "vcs", "workflow"]
---

# Git Workflow & Semantic Commits Skill

## Conventional Commit Standards
Format commit messages strictly following:
`<type>(<scope>): <short summary>`

Types:
- `feat`: A new feature
- `fix`: A bug fix
- `docs`: Documentation changes
- `style`: Formatting or cosmetic changes
- `refactor`: Code change that neither fixes a bug nor adds a feature
- `perf`: Performance optimization
- `test`: Adding or fixing tests
- `chore`: Build tools, dependencies, or auxiliary tasks
