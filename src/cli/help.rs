use crate::formats::FORMAT_IDS;

use super::ui::theme::Style;

pub fn help_text(style: &Style) -> String {
    format!(
        "{title} — pack images into an optimized atlas + manifests

{usage}
  jtp pack [dir] [options]
  jtp init [dir] [--force]
  jtp help
  jtp --version

{commands}
  pack    scan <dir>, pack an atlas and write manifests (config: packer.config.json in <dir>)
  init    write a starter config into <dir>

{options}
  -c, --config <file>   config path (default: auto-discovered in <dir>)
  -o, --out <dir>       output directory (overrides config)
      --name <base>     atlas base name, e.g. atlas -> atlas.png / atlas.json
  -f, --format <ids>    manifest formats, comma separated (available: {formats})
      --max-size <WxH>  max page size, e.g. 2048x2048
      --padding <n>     transparent gap between sprites
      --extrude <n>     edge replication around sprites
      --no-trim         keep transparent borders (disable cropping)
      --no-animations   disable animation auto-detection
  -j, --jobs <n>        parallel decode/encode jobs
      --dry-run         compute everything, write nothing
      --check           exit code 3 when generated files are stale
      --clean           delete pages left over from a previous run
      --json            print the machine-readable report to stdout
  -v, --verbose         verbose logs
  -q, --quiet           only warnings/errors
  -h, --help            show this help
  -V, --version         print version

{examples}
  jtp pack ./assets
  jtp pack ./assets --out ../client/public/sprites --dry-run
  jtp pack ./assets --check
  jtp init ./assets
",
        title = style.bold("just-texture-packer"),
        usage = style.bold("Usage"),
        commands = style.bold("Commands"),
        options = style.bold("Options"),
        formats = FORMAT_IDS.join(", "),
        examples = style.bold("Examples")
    )
}
