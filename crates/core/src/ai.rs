//! Connecting AI agents through the Trellis skill, which teaches an agent to
//! work with the library by running the `trellis` command-line tool: the
//! skill itself, installing it where Claude Code or Codex look, and a prompt
//! that has any other agent install it.

use std::path::{Path, PathBuf};

/// The skill as it lives in the repository, with every platform's default CLI
/// location; [`skill_for`] fills in this computer's.
pub const SKILL: &str = include_str!("../../../skills/trellis/SKILL.md");

const CLI_START: &str = "<!-- trellis-cli -->";
const CLI_END: &str = "<!-- /trellis-cli -->";

/// The `trellis` command-line tool beside the running app (inside
/// Trellis.app on macOS).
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
2. Check that you can run the Trellis command-line tool the skill names: run it with \
`collections`. If that fails, tell me what went wrong.
3. Tell me where you saved the skill.

<<<SKILL.md
{}
SKILL.md>>>
",
        skill_for(cli).trim_end()
    )
}

/// Agents whose skills folder Trellis knows, by name and the folder under
/// the home directory where each keeps user-level skills.
pub const AGENTS: &[(&str, &str)] = &[
    ("Claude Code", ".claude/skills"),
    ("Codex", ".codex/skills"),
];

/// An agent's skills folder, from [`AGENTS`], under this user's home.
pub fn skills_dir(folder: &str) -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(folder))
}

/// Saves the skill as `trellis/SKILL.md` in `skills_dir`, replacing an older
/// one. Returns the file written.
pub fn install_skill(skills_dir: &Path, cli: &Path) -> std::io::Result<PathBuf> {
    let dir = skills_dir.join("trellis");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("SKILL.md");
    std::fs::write(&file, skill_for(cli))?;
    Ok(file)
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
            "The tool is `/Applications/Trellis.app/Contents/MacOS/trellis` on this computer. Below it"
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
    fn installs_where_the_agent_looks() {
        let home = tempfile::tempdir().unwrap();
        let skills = home.path().join(AGENTS[0].1);
        let cli = Path::new("/usr/bin/trellis");
        let file = install_skill(&skills, cli).unwrap();
        assert_eq!(file, skills.join("trellis/SKILL.md"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), skill_for(cli));
        // Again, over the older copy.
        install_skill(&skills, cli).unwrap();
    }
}
