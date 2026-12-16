# Developer tools adapter

## Scope and integration

`official.developer` is an opt-in foreground module, with an OnDemand `tools` unit, an estimated 16 MiB host reservation, and zero idle retention. This estimate is not a measurement of Git's process memory. It does not launch anything when merely enabled.

| Native ABI op | Request | Result |
|---|---|---|
| developer_capabilities | none | `{git: bool}` reports whether the trusted installed Git binary can be located; not a promise that every repository can be inspected |
| developer_git_status | `path`, optional `includeIgnored` (false), `maxResults` (500, range 1–2000) | Repository root and branch state, OID, detached/unborn status, upstream/ahead/behind, totals, porcelain rows and truncation |
| developer_paths | existing `path`, optional existing directory `base` | Canonical absolute path, filename, relative path or null across roots, file URI, PowerShell literal, Windows argv token, optional CMD token |
| developer_terminal | existing directory `path`, `shell: "powershell" \| "cmd"`, `confirmed: true` | Process launch result with PID, directory, fixed executable and shell name |

The repository is discovered by walking physical ancestors until a conventional .git directory is found. A regular selected file resolves through its parent. A non-repository returns `repository:false`; an unsupported or invalid repository produces an explicit error. All Git results apply to the whole discovered worktree, rather than only the selected subdirectory. `rows[].xy` is the two-character porcelain status; `rows[].index` and `rows[].worktree` are its components. `kind` is tracked, unmerged, untracked, ignored, or rename (parser accepts the format, but detection is disabled). Untracked directories may be grouped; counts are rows, not a recursive file count. `clean` excludes ignored entries and intentionally excluded submodule contents. No remote lookup is performed; upstream/ahead/behind reflect local refs. No Git staging, commit, branch change, checkout, arbitrary commands, or editor launch is exposed.

Paths are canonical existing regular files/directories; leaf links, device paths, alternate data streams and verbatim-only names whose ordinary spelling would be unsafe are rejected. The URI uses UTF-8 percent encoding and drive/UNC forms. PowerShell literal uses single-quote doubling, and is unavailable for smart quotes/control characters; use with `-LiteralPath` where applicable. Windows argument follows CRT argument quoting, not arbitrary shell grammar. The CMD copy token is unavailable for percent/exclamation expansion and is for one native-process argument, not a script, CALL expression or general batch command. The adapter does not copy to the clipboard or execute the returned strings. UI owns explicit copying.

The terminal action uses GetSystemDirectoryW and fixed System32 Windows PowerShell/CMD executables. CreateProcessW receives the chosen directory as its working-directory parameter, never interpolated into a shell command. A genuine new console is requested, with no inherited redirected standard handles; PowerShell profiles and CMD AutoRun are disabled. No arbitrary command string, user-supplied executable, arguments or elevation. The terminal belongs to the user after the explicit launch; ordinary interactive terminal commands have the user's normal privileges. Only local fixed-drive directories are supported for Git/terminal.

## Dependency selection and distribution

Git CLI is preferred here over implementing repository/index/ignore/merge semantics independently. It is already installed on this machine as Git for Windows 2.51.1.windows.1. Git is GPLv2 (see official links below); Git for Windows also ships third-party components. FileStudio invokes a separately installed executable and does not copy or redistribute its binaries, link its libraries, auto-install or update it. Future redistribution needs a separate review of exact package licensing and notices.

The adapter uses only the machine HKLM GitForWindows InstallPath, requires the resolved installation to be inside machine Program Files, and resolves the actual mingw64/bin/git.exe, not the cmd wrapper, PATH, a repo-local executable or user registry. The machine installation/ACLs are a trust assumption; the binary is not independently signature-verified, and portable/custom per-user installations are deliberately unavailable. PowerShell/CMD are the installed OS utilities; no additional terminal package is distributed.

## Safety boundary

- Only the two fixed commands `git config --file … --no-includes --null --list` and `git status --porcelain=v2 --branch --ahead-behind -z --no-renames --ignore-submodules=all …` are used. Git normal discovery retains ownership checks; no safe.directory wildcard or bypass is configured.
- The selected conventional repo config is checked before status and rechecked by stamp afterwards. Config includes, external clean/process filter definitions, external diff driver commands/textconv, redirected worktrees, promisor/partial-clone settings, and unsupported repository extensions are rejected. Known metadata file/dir paths must be physical; alternate object directories, linked worktrees, submodule .git pointer files and common-dir redirections are rejected. SHA-256 object format is supported.
- Git starts suspended in its trusted executable directory. It is assigned to a Job Object before execution: 1 process, 256 MiB process/job commit cap, kill on close. Explicit handle list limits inherited handles to the three stdio pipes. It is resumed only after successful assignment. Each invocation has a 20-second deadline, cancellation polling, concurrent bounded output reads (config 256 KiB, status 4 MiB, stderr 64 KiB). Large output is rejected rather than silently parsed from incomplete bytes; valid completed status is additionally row-limited.
- Child environment is constructed from scratch, removing inherited GIT_DIR, GIT_CONFIG_COUNT, GIT_TRACE, PATH and credential/SSH settings. Global/system config and attributes are suppressed, including user-wide ignore rules. Overrides disable fsmonitor, hooks, external diff, optional locks, untracked cache, split-index writes, submodule recursion/summary, and Git transport protocols. GIT_NO_LAZY_FETCH and explicit denial of promisor repositories prevent ordinary lazy-fetch paths.
- This is a restricted read-only Git adapter, **not an OS security sandbox or network firewall**. The OS process retains the user's filesystem rights. Git still parses repository-controlled configuration, index, refs, object data and attributes; same-user races, deeply nested reparse points, cloud recall/network filesystem activity, engine vulnerabilities, and future Git behavior remain risks. Job Objects restrict processes and resources, not arbitrary filesystem or socket access. Do not describe the result as safe for every hostile repository or promise no OS-level network traffic. Only local fixed drives and conventional physical worktrees are accepted; use an actual security sandbox for arbitrary untrusted Git repositories. Config preflight and stamps are not atomic against adversarial concurrent mutation.
- Suppression of global config, external filters, renames and submodule changes means results can differ from interactive Git. No status rows from unsupported repository configurations are fabricated. No background scan, fetch, network connection request or write command is implemented.

## Reproduce

From repository root after native DLL integration:

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --release --locked --offline --manifest-path native-bridge/Cargo.toml
python native-bridge/tests/developer_smoke.py
```

The fixture creates disposable real repositories only. Latest local run passed unborn/main/upstream/detached branch state; Unicode/space/ampersand path records; staged/unstaged/untracked/ignored status and row bounds; a real SHA-256 merge conflict; dirty real submodule exclusion; Git config/environment injection guards; index hash and modification time unchanged; no index.lock; linked worktree rejection; path/URI formatting and terminal argument/confirmation rejection. The default test does not create an interactive console. If explicitly requested, `--launch-terminal cmd` or `--launch-terminal powershell` additionally launches a visible terminal; this optional path has not been run by the worker. Large-repository timings, memory measurements, OS sandboxing and other installed Git versions remain unverified.

## Official references

- Git porcelain format and scope: https://git-scm.com/docs/git-status
- Git environment and optional-lock/network options: https://git-scm.com/docs/git
- Git configuration and fsmonitor: https://git-scm.com/docs/git-config
- Git license: https://git-scm.com/about
- Windows job objects: https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects
- Process creation flags: https://learn.microsoft.com/en-us/windows/desktop/ProcThread/process-creation-flags
- AssignProcessToJobObject: https://learn.microsoft.com/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject
