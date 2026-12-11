//! Connecting AI assistants: the `trellis mcp` server's configuration for
//! their apps, and the Trellis skill that teaches them to use the library.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The skill as it lives in the repository, with every platform's default CLI
/// location; [`skill_for`] fills in this computer's.
pub const SKILL: &str = include_str!("../../../skills/trellis/SKILL.md");

const CLI_START: &str = "<!-- trellis-cli -->";
const CLI_END: &str = "<!-- /trellis-cli -->";

/// The `trellis` command-line tool beside the running app (inside
/// Trellis.app on macOS), which also serves MCP.
pub fn cli_beside(exe: &Path) -> PathBuf {
    exe.parent()
        .unwrap_or(Path::new(""))
        .join(format!("trellis{}", std::env::consts::EXE_SUFFIX))
}

/// The skill, telling the assistant exactly where this computer's CLI is.
pub fn skill_for(cli: &Path) -> String {
    match (SKILL.find(CLI_START), SKILL.find(CLI_END)) {
        (Some(start), Some(end)) if start < end => format!(
            "{}`{}` on this computer{}",
            &SKILL[..start],
            cli.display(),
            &SKILL[end + CLI_END.len()..]
        ),
        _ => SKILL.to_string(),
    }
}

/// Where Claude Code looks for the user's own skills.
pub fn claude_code_skill_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".claude").join("skills").join("trellis"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillStatus {
    NotInstalled,
    /// Installed, but from another version of Trellis or edited since.
    Different,
    Current,
}

pub fn skill_status(dir: &Path, cli: &Path) -> SkillStatus {
    match std::fs::read_to_string(dir.join("SKILL.md")) {
        Err(_) => SkillStatus::NotInstalled,
        Ok(text) if text == skill_for(cli) => SkillStatus::Current,
        Ok(_) => SkillStatus::Different,
    }
}

/// Writes the skill into `dir` (the skill's own folder), replacing it.
pub fn install_skill(dir: &Path, cli: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("SKILL.md");
    let tmp = dir.join("SKILL.md.tmp");
    std::fs::write(&tmp, skill_for(cli))?;
    std::fs::rename(tmp, path)
}

/// The skill as a ZIP holding a `trellis/` folder: what Claude's apps take
/// under Settings → Capabilities → Skills.
pub fn write_skill_zip(path: &Path, cli: &Path) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("trellis/SKILL.md", opts)
        .map_err(std::io::Error::other)?;
    zip.write_all(skill_for(cli).as_bytes())?;
    zip.finish().map_err(std::io::Error::other)?;
    Ok(())
}

/// The `mcpServers` entry that Claude Desktop, Cursor, Windsurf and most other
/// MCP apps read from their JSON configuration.
pub fn mcp_config(cli: &Path) -> String {
    let config = serde_json::json!({
        "mcpServers": {
            "trellis": {
                "command": cli.display().to_string(),
                "args": ["mcp"],
            }
        }
    });
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

fn shell_quote(path: &Path) -> String {
    let s = path.display().to_string();
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-:\\".contains(c))
    {
        s
    } else if cfg!(windows) {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Registers the server with Claude Code for every project.
pub fn claude_code_command(cli: &Path) -> String {
    format!(
        "claude mcp add --scope user trellis -- {} mcp",
        shell_quote(cli)
    )
}

/// Registers the server with OpenAI's Codex CLI.
pub fn codex_command(cli: &Path) -> String {
    format!("codex mcp add trellis -- {} mcp", shell_quote(cli))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skill_names_this_computers_cli() {
        let cli = Path::new("/Applications/Trellis.app/Contents/MacOS/trellis");
        let skill = skill_for(cli);
        assert!(skill.starts_with("---\nname: trellis\ndescription: "));
        assert!(skill.contains(
            "The tool is `/Applications/Trellis.app/Contents/MacOS/trellis` on this computer. It only"
        ));
        assert!(!skill.contains("trellis-cli -->"));
    }

    #[test]
    fn installs_and_reports_the_skill() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join("trellis");
        let cli = Path::new("/opt/trellis/trellis");
        assert_eq!(skill_status(&skill, cli), SkillStatus::NotInstalled);
        install_skill(&skill, cli).unwrap();
        assert_eq!(skill_status(&skill, cli), SkillStatus::Current);
        assert_eq!(
            skill_status(&skill, Path::new("/elsewhere/trellis")),
            SkillStatus::Different
        );

        let zip_path = dir.path().join("trellis.zip");
        write_skill_zip(&zip_path, cli).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path).unwrap()).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("trellis/SKILL.md").unwrap(), &mut text)
            .unwrap();
        assert_eq!(text, skill_for(cli));
    }

    #[test]
    fn configures_mcp_clients() {
        let cli = Path::new("/Applications/Trellis.app/Contents/MacOS/trellis");
        let config: serde_json::Value = serde_json::from_str(&mcp_config(cli)).unwrap();
        assert_eq!(config["mcpServers"]["trellis"]["args"][0], "mcp");
        assert_eq!(
            claude_code_command(cli),
            "claude mcp add --scope user trellis -- /Applications/Trellis.app/Contents/MacOS/trellis mcp"
        );
        #[cfg(not(windows))]
        assert_eq!(
            codex_command(Path::new("/Users/a b/trellis")),
            "codex mcp add trellis -- '/Users/a b/trellis' mcp"
        );
    }
}
