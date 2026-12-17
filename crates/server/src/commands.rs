//! The registry of CLI commands. A package adds one [`CommandModule`] to the list in
//! `crates/cli/src/modules.rs`; a command name registered twice fails when the binary
//! starts, and the message names both modules.

use std::path::PathBuf;
use std::process::ExitCode;

use schedule::{Duplicate, unique};

/// What a command is given.
#[derive(Clone, Debug)]
pub struct Context {
    /// The data folder: `--data`, else `$REHEARSAL_HOME`, else `~/Rehearsal` (`~/.rehearsal`
    /// when that is a git checkout).
    pub data: PathBuf,
    /// The binary's version.
    pub version: &'static str,
}

/// A command's work: it reads its own arguments and prints its own output.
pub type CommandFn = fn(&Context, &[String]) -> ExitCode;

#[derive(Clone, Debug)]
pub struct Command {
    pub name: &'static str,
    /// One line, for `rehearsal help`.
    pub about: &'static str,
    /// Left out of `help`: a command the binary runs itself, never you.
    pub hidden: bool,
    pub run: CommandFn,
}

/// The commands one package registers.
#[derive(Clone, Debug)]
pub struct CommandModule {
    /// The module's name, as error messages show it.
    pub name: &'static str,
    pub commands: Vec<Command>,
}

/// Every registered command, each name once.
#[derive(Clone, Debug)]
pub struct Commands {
    list: Vec<Command>,
}

impl Commands {
    pub fn new(modules: Vec<CommandModule>) -> Result<Commands, Duplicate> {
        unique(
            "command",
            modules
                .iter()
                .flat_map(|m| m.commands.iter().map(|c| (c.name.to_owned(), m.name))),
        )?;
        Ok(Commands {
            list: modules.into_iter().flat_map(|m| m.commands).collect(),
        })
    }

    pub fn find(&self, name: &str) -> Option<&Command> {
        self.list.iter().find(|c| c.name == name)
    }

    /// The commands `help` lists, in registration order.
    pub fn listed(&self) -> impl Iterator<Item = &Command> {
        self.list.iter().filter(|c| !c.hidden)
    }
}
