//! The `config` commands.

use std::path::Path;

use kimquy_node::{Origin, Scope};

use super::args::ConfigCommand;
use super::{error, load_config};

pub fn config(config_path: &Path, command: ConfigCommand) -> Result<(), String> {
  match command {
    ConfigCommand::Show { catalog, file } => {
      let config = load_config(config_path)?;
      let scope = match file {
        Some(file) => Scope::File(
          catalog,
          file
            .parse()
            .map_err(|_| format!("{file} is not a ContentID"))?,
        ),
        None => catalog.map_or(Scope::Global, Scope::Catalog),
      };
      for (name, value, origin) in config.show(scope).map_err(error)? {
        let origin = match origin {
          Origin::Default => "default",
          Origin::Global => "global",
          Origin::Catalog => "catalog",
          Origin::File => "file",
        };
        println!("{name} = {value}  ({origin})");
      }
      Ok(())
    }
  }
}
