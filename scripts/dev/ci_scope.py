"""Select PR checks from the merge diff. Releases never use these shortcuts."""
import os
import subprocess


PACKAGE_INPUTS = (
    ".github/workflows/", "scripts/release/", "scripts/dev/ci_scope.py",
    "apps/desktop/assets/", "apps/desktop/THIRD_PARTY_NOTICES.md",
    ".cargo/",
)

# Exercise application paths in one Linux package. Packaging inputs above
# also need the native ARM toolchain, library audit and AppImage smoke tests.
APP_INPUTS = (
    "apps/desktop/src/lifecycle", "apps/desktop/src/updates",
    "apps/desktop/src/main.rs", "apps/desktop/src/app.rs", "apps/cli/", "crates/caelum-core/src/updates",
    "crates/caelum-core/src/desktop", "crates/caelum-core/src/application/persistence",
)

# Unknown files and shared CI inputs still exercise the native desktop.
LINUX_ONLY = {
    ".github/workflows/linux-desktop.yml",
    "scripts/release/install_linux_dependencies.sh",
    "scripts/release/linux_appimage.py",
    "scripts/release/package_linux_assets.sh",
    "scripts/release/smoke_linux_app.py",
    "scripts/release/smoke_linux_package.sh",
    "scripts/release/test_linux_appimage.py",
}
MACOS_PACKAGE_ONLY = {
    "scripts/release/macos_libraries.sh",
    "scripts/release/package_macos_app.sh",
    "scripts/release/package_macos_assets.sh",
    "scripts/release/smoke_macos_app.py",
    "scripts/release/test_smoke_macos_app.py",
    "scripts/release/test_verify_dmg.py",
    "scripts/release/verify_dmg.py",
}
TOOLING_ONLY = {
    "Makefile", "nova.toml", "flake.nix", "flake.lock",
    ".github/workflows/codeql.yml", ".github/workflows/contribution.yml",
    ".github/workflows/labeler.yml",
}
PREVIEW_WORKFLOW = ".github/workflows/previews.yml"
WORKSPACE_FIXTURE = "docs/design/workspace.json"  # Compiled into the desktop with include_str!

# Always cover common entry points, then add interactions for the affected UI.
SMOKE = ("home", "messages", "session-feed", "settings", "overview", "composer-options")
SCENES = {
    "app": ("window-chrome", "compact", "crowded"),
    "automations": ("automations", "automations-attention", "automations-cause", "automations-history",
                    "automations-missing", "automations-empty", "automations-starter", "automations-edit",
                    "automations-gate", "automations-target", "automations-repeat"),
    "checkouts": ("sidebar-worktrees", "worktree-manager"),
    "commands": ("command-palette", "command-search"),
    "composer": ("composer-attachments", "composer-split", "composer-queued"),
    "diagrams": ("mermaid", "mermaid-fallback"),
    "home": ("home-draft", "home-projects", "home-empty"),
    "live/sidebar": ("sidebar-chats", "session-feed-current", "session-feed-drag", "session-feed-many"),
    "live/composer": ("composer-attachments", "composer-split", "composer-queued"),
    "live/navigation": ("sidebar-chats", "sidebar-projects", "project-switcher"),
    "live/selection": ("selection", "vercel-selection"),
    "live/transcript": ("work-fold", "tool-running", "message-actions", "math", "vercel-math"),
    "models": ("models", "models-settings"),
    "overview": ("overview-sidebar", "overview-pr-list", "overview-long"),
    "palette": ("command-palette", "command-search", "project-switcher"),
    "panels": ("files-tree", "review", "changes-statuses", "terminal"),
    "remote": ("remote-working", "ssh-machines", "ssh-checkout-picker"),
    "settings": ("providers", "notifications", "storage"),
    "split": ("composer-split", "split-overview"),
    "terminal": ("terminal",),
    "theme": ("compact", "crowded", "inspector", "review"),
    "ui": ("thread-tabs", "thread-switcher", "window-chrome", "sidebar-chats"),
    "ui/markdown": ("math", "vercel-math"),
    "updates": ("update-downloading", "update-failed", "update-success"),
}


def scope(paths):
    sources = {p for p in paths if p == WORKSPACE_FIXTURE or (
        not p.startswith("docs/") and p not in ("README.md", "AGENTS.md", ".github/PULL_REQUEST_TEMPLATE.md")
    )}
    inputs = sources - TOOLING_ONLY
    shared = inputs - LINUX_ONLY - MACOS_PACKAGE_ONLY
    manifest = any(p.split("/")[-1] in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "build.rs")
                   for p in shared)
    # The desktop binary depends on core and protocol, never the reverse.
    desktop_only = bool(sources) and not manifest and all(
        p.startswith("apps/desktop/src/") and p.endswith(".rs") for p in sources
    )
    packaging = not paths or manifest or any(
        p == "LICENSE" or p.startswith(PACKAGE_INPUTS) for p in shared - {PREVIEW_WORKFLOW}
    )
    app = any(p.startswith(APP_INPUTS) for p in shared)
    linux_arm64 = packaging or bool(inputs & LINUX_ONLY)
    desktop = [p.removeprefix("apps/desktop/src/") for p in paths if p.startswith("apps/desktop/src/")]
    preview = manifest or desktop or WORKSPACE_FIXTURE in shared or any(p.startswith((
        "apps/desktop/assets/", "apps/desktop/preview/", "scripts/dev/ci_scope.py",
        ".github/workflows/ci.yml", PREVIEW_WORKFLOW,
    )) for p in paths)
    labels = set(SMOKE) if preview else set()
    for area, scenes in SCENES.items():
        if any(path == area + ".rs" or path.startswith(area + "/") for path in desktop):
            labels.update(scenes)
    return {
        "docs": str(bool(paths) and not sources).lower(),
        "desktop_only": str(desktop_only).lower(),
        "native_desktop": str(not paths or bool(shared)).lower(),
        "macos_package": str(packaging or app or bool(inputs & MACOS_PACKAGE_ONLY)).lower(),
        "linux_package": str(linux_arm64 or app).lower(),
        "package_arm64": str(linux_arm64).lower(),
        "dev_bundle": str("scripts/dev/macos_app.py" in paths).lower(),
        "previews": " ".join(sorted(labels)),
    }


if __name__ == "__main__":
    # GitHub checks out the synthetic PR merge. Include deleted and renamed
    # paths, without GitHub's changed-file API limits or shell interpolation.
    diff = subprocess.check_output(["git", "diff", "--name-only", "--no-renames", "-z", "HEAD^1", "HEAD"])
    paths = [os.fsdecode(path) for path in diff.split(b"\0") if path]
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        for key, value in scope(paths).items():
            print(f"{key}={value}", file=output)
            print(f"{key}={value}")
