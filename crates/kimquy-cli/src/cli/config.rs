//! The `config` commands.

use std::path::Path;

use kimquy_node::{Origin, Scope};

use super::args::ConfigCommand;
use super::{error, load_config};

pub fn config(config_path: &Path, command: ConfigCommand) -> Result<(), String> {
  match command {
    ConfigCommand::Show { catalog } => {
      let config = load_config(config_path)?;
      let scope = catalog.map_or(Scope::Global, Scope::Catalog);
      for (name, value, origin) in config.show(scope).map_err(error)? {
        let origin = match origin {
          Origin::Default => "default",
          Origin::Global => "global",
          Origin::Catalog => "catalog",
        };
        println!("{name} = {value}  ({origin})");
      }
      Ok(())
    }
  }
}
