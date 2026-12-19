# PolyKeel repository workflow

- Use `development` for routine work, including code, tests, examples, documentation and commits. This is the default when the user omits the branch.
- Check the active branch and working tree before editing and again before committing. If needed, switch to `development` while preserving existing changes. If only `origin/development` exists, track it locally.
- Reserve `main` for releases and deployment. Promote changes from `development` to `main` only when the user explicitly requests a release or deployment.
