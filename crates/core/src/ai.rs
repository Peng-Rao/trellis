//! Connecting AI assistants: the `trellis mcp` server's configuration for
//! their apps, and a prompt that has an agent install the Trellis skill, which
//! teaches it to use the library.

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

/// A message the user sends their AI agent so it installs the skill itself,
/// wherever that agent keeps skills. The skill travels inside it, so nothing
/// is downloaded.
pub fn skill_prompt(cli: &Path) -> String {
    format!(
        "Please install the Trellis skill below for me. Trellis is my reference manager, and \
the skill tells you how to work with my library of papers.

1. Save the text between the SKILL.md markers, exactly as it is, as a skill named \
\"trellis\" in your user-level skills folder: ~/.claude/skills/trellis/SKILL.md for Claude \
Code, ~/.codex/skills/trellis/SKILL.md for Codex, or wherever you keep skills. If you don't \
support skills, add it to your global instructions instead. Replace any older version.
2. Check whether you can see the Trellis MCP tools (search_papers, read_paper, …). If you \
can't, tell me: I can connect them in Trellis → Settings → AI.
3. Tell me where you saved the skill.

<<<SKILL.md
{}
SKILL.md>>>
",
        skill_for(cli).trim_end()
    )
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
    fn the_prompt_carries_the_whole_skill() {
        let cli = Path::new("/opt/trellis/trellis");
        let prompt = skill_prompt(cli);
        assert!(prompt.starts_with("Please install the Trellis skill"));
        assert!(prompt.contains(&format!(
            "<<<SKILL.md\n{}\nSKILL.md>>>",
            skill_for(cli).trim_end()
        )));
        assert!(prompt.contains("`/opt/trellis/trellis` on this computer"));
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
