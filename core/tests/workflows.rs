//! Los flujos de GitHub no meten datos de fuera en sus guiones (D520): GitHub
//! escribe el valor de `${{ … }}` dentro del texto de `run:` antes de que el
//! intérprete lo lea, así que una etiqueta con `$(…)` se ejecutaría. Lo que haga
//! falta va en `env:` y se lee como `$env:…`.

use std::path::Path;

/// Las expresiones `${{ … }}` de los `run:` de `yaml`, cada una con su línea.
/// `matrix.` no cuenta: sus valores están escritos en el propio flujo.
fn pasted_in_scripts(yaml: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    // La sangría del `run:` abierto, mientras duren sus líneas.
    let mut script: Option<usize> = None;
    for (i, line) in yaml.lines().enumerate() {
        let text = line.trim_start();
        if text.is_empty() {
            continue;
        }
        let indent = line.len() - text.len();
        if script.is_some_and(|at| indent <= at) {
            script = None;
        }
        if script.is_none() {
            // En `- run:` la clave empieza tras el guion.
            let key = text.trim_start_matches("- ").trim_start();
            if key.starts_with("run:") {
                script = Some(indent + text.len() - key.len());
            }
        }
        if script.is_some() {
            for part in line.split("${{").skip(1) {
                let what = part.split("}}").next().unwrap_or(part).trim();
                if !what.starts_with("matrix.") {
                    found.push((i + 1, what.to_string()));
                }
            }
        }
    }
    found
}

#[test]
fn the_check_sees_every_way_of_writing_a_script() {
    let yaml = "\
jobs:
  a:
    steps:
      - run: echo ${{ inputs.name }}
      - name: b
        env:
          TAG: ${{ github.ref_name }}
        run: |
          echo $env:TAG ${{ matrix.target }}

          echo \"${{github.head_ref}}\" ${{ github.sha }}
        shell: ${{ github.x }}
      - uses: x@v1
        with:
          name: ${{ github.ref_name }}
";
    let found = pasted_in_scripts(yaml);
    let found: Vec<_> = found.iter().map(|(n, w)| (*n, w.as_str())).collect();
    assert_eq!(found, [(4, "inputs.name"), (11, "github.head_ref"), (11, "github.sha")]);
}

#[test]
fn no_workflow_pastes_outside_data_in_a_script() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows");
    let mut bad = Vec::new();
    let mut seen = 0;
    for file in std::fs::read_dir(&dir).expect("los flujos").flatten() {
        let path = file.path();
        if !path.extension().is_some_and(|e| e == "yml" || e == "yaml") {
            continue;
        }
        seen += 1;
        let yaml = std::fs::read_to_string(&path).expect("flujo");
        let name = file.file_name();
        bad.extend(
            pasted_in_scripts(&yaml)
                .into_iter()
                .map(|(n, w)| format!("{}:{n}: {w}", name.to_string_lossy())),
        );
    }
    assert!(seen >= 2, "{seen} flujos en {}", dir.display());
    assert!(bad.is_empty(), "pásalo por env: y léelo como $env:…\n{}", bad.join("\n"));
}
