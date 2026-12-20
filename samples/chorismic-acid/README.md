# Chorismic acid

These cases reproduce the geometries and orbital bases of [RustiQ #302](https://github.com/mveril/RustiQ/issues/302) and [#303](https://github.com/mveril/RustiQ/issues/303). Each has its own geometry. Both inputs use density fitting for Coulomb and exchange (DF-JK).

| Input | Orbital basis | Auxiliary basis |
| --- | --- | --- |
| [cc-pVDZ (David #302)](cc-pvdz/calculation.toml) | `cc-pvdz` | `cc-pvdz-jkfit` |
| [def2-TZVP (David #303)](def2-tzvp/calculation.toml) | `def2-tzvp` | `def2-universal-jkfit` |

With online basis downloads enabled, RustiQ can fetch the orbital bases and
`def2-universal-jkfit`. Basis Set Exchange does not provide `cc-pvdz-jkfit`
under that name. To reproduce #302, export the H, C and O entries from
[PySCF's cc-pVDZ-JKFIT basis](https://pyscf.org/user/df.html) in BSE JSON
format and import them. With PySCF installed in the active Python environment:

```sh
python3 - <<'PY'
import json
from pathlib import Path
from pyscf import gto

name = "cc-pvdz-jkfit"
elements = {}
for symbol in ("H", "C", "O"):
    shells = []
    for angular_momentum, *primitives in gto.basis.load(name, symbol):
        exponents, *coefficients = zip(*primitives, strict=True)
        shells.append({
            "function_type": "gto_spherical" if angular_momentum >= 2 else "gto",
            "region": "",
            "angular_momentum": [angular_momentum],
            "exponents": [str(value) for value in exponents],
            "coefficients": [[str(value) for value in col] for col in coefficients],
        })
    elements[str(gto.charge(symbol))] = {
        "electron_shells": shells,
        "references": [],
    }

basis = {
    "molssi_bse_schema": {"schema_type": "complete", "schema_version": "0.1"},
    "name": name,
    "names": [name],
    "version": "1",
    "revision_description": "H, C, and O exported from PySCF",
    "revision_date": "2010-02-11",
    "description": "Coulomb/exchange fitting basis for cc-pVDZ",
    "family": "dunning_fit",
    "role": "jkfit",
    "function_types": ["gto", "gto_spherical"],
    "auxiliaries": {},
    "tags": [],
    "elements": elements,
}
Path(f"{name}.json").write_text(json.dumps(basis, indent=2) + "\n", encoding="utf-8")
PY
rustiq basis import cc-pvdz-jkfit.json
```

From the repository root:

```sh
rustiq run samples/chorismic-acid/cc-pvdz/calculation.toml
rustiq run samples/chorismic-acid/def2-tzvp/calculation.toml
```

The [conventional ERI benchmark](../../tools/benchmarks/compare_stored_eri.sh)
still uses the #302 geometry, but explicitly selects the conventional
representation when generating its direct and stored inputs.
