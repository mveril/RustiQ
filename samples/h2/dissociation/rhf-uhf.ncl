let distances = std.array.generate
  (fun index => { scan_index = index, bond_length = 0.5 + 0.05 * index })
  51 in
let make_geometry = fun r => {
  comment = "H2 bond dissociation",
  atoms = [
    ["H", 0, 0, -r / 2],
    [1, 0, 0, r / 2],
  ],
} in
let methods = [
  {
    label = "RHF",
    hf_method = "Rhf",
    guess = { type = "CoreHamiltonian" },
  },
  {
    label = "UHF",
    hf_method = "Uhf",
    guess = {
      type = "OneElectron",
      perturbation = {
        distribution = "Normal",
        mean = 0.0,
        std_dev = 0.000001,
        seed = 253,
      },
    },
  },
] in
std.array.flat_map
  (fun settings => std.array.map
    (fun point => let r = point.bond_length in {
      molecule = {
        geometry = make_geometry r,
        units = "Angstrom",
        charge = 0,
        multiplicity = 1,
      },
      basis.name = "sto-3g",
      method.hf.method = settings.hf_method,
      method.hf.guess = settings.guess,
      method.hf.max_iterations = 250,
      method.hf.diis = { enabled = true, max_history = 6 },
      metadata = {
        label = "H2 - %{r} Angstrom (%{settings.label})",
        study = "H2 dissociation",
        scan_index = point.scan_index,
        bond_length = r,
        units = "Angstrom",
        basis = "sto-3g",
        method = settings.label,
      },
    }) distances)
  methods
