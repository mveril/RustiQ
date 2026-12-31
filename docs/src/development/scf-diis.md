# DIIS acceleration in SCF

Direct inversion in the iterative subspace (DIIS) uses recent residuals
to choose the next trial operator. Add it after validating the
[unaccelerated SCF update](implement-scf-method.md#trace-one-update-before-enabling-diis).
PySCF describes Fock extrapolation using a commutator residual. Psi4's
HF guide places DIIS alongside other convergence accelerators.
[PySCF SCF guide](https://pyscf.org/user/scf) ·
[Psi4 HF guide](https://psi4.github.io/psi4docs/master/scf.html)

## From residual history to a trial operator

The generic `Pulay` engine in `crates/rustiq-core/src/diis.rs` stores a
bounded history of value–residual pairs. Its `DiisSpace` interface
supplies the residual inner product and the weighted combination of
values. In ROHF, both are matrices in the same fixed retained
orthonormal basis. The value is the effective Fock matrix and the
residual measures stationarity under rotations between differently
occupied orbitals.

For residuals \\(R_i\\), Pulay chooses coefficients \\(c_i\\) to minimize
the squared norm of their weighted sum under the constraint
\\(\\sum_i c_i=1\\). The engine solves a linear system built from the
Gram matrix of the residuals and that constraint. With
\\(B_{ij}=\\operatorname{tr}(R_i^\\mathsf{T}R_j)\\), the system and
operator combination are

\\[
\\begin{pmatrix} B & -\\mathbf{1} \\\\ -\\mathbf{1}^\\mathsf{T} & 0 \\end{pmatrix}
\\begin{pmatrix} c \\\\ \\lambda \\end{pmatrix} =
\\begin{pmatrix} 0 \\\\ -1 \\end{pmatrix},
\\qquad F_\\mathrm{trial}=\\sum_i c_i F_i.
\\]

The minimization uses historical residuals. The next
physical residual is evaluated after diagonalization and rebuilding.

The colors identify the model implementation (green), the DIIS module
(orange), and the driver (blue).

```mermaid
flowchart TD
    Pair["Store the effective operator and its physical residual"] --> Solve["Solve for Pulay weights using recent residuals"]
    Solve --> Check{"Usable weighted operator?"}
    Check -->|Yes| Mix["Use the weighted operator"]
    Check -->|No| Fallback["Use the current effective operator"]
    Mix --> Update["Diagonalize, fill occupations and rebuild the physical state"]
    Fallback --> Update
    Update --> Next["Report physical energy and residual to the driver"]
    classDef model fill:#dcfce7,stroke:#15803d,color:#111827
    classDef diis fill:#ffedd5,stroke:#c2410c,color:#111827
    classDef driver fill:#dbeafe,stroke:#1d4ed8,color:#111827
    class Pair,Solve,Check diis
    class Mix,Fallback,Update model
    class Next driver
```

The diagram assumes DIIS is enabled. The engine needs at least two
entries to extrapolate. It retries with progressively shorter suffixes of the history if the linear
solve fails, coefficients are nonfinite, the sum of their absolute values
exceeds ten, or the combined matrix contains nonfinite entries. The model falls back to the
current operator if the engine returns no extrapolation.

## Connect the HF adapter

The HF adapter in `scf/hf/diis.rs` can build a commutator residual from a
Fock, density and overlap matrix. UHF uses the same weights across
its alpha and beta channels. ROHF calls `extrapolate_with_error`
with its effective operator and its own occupation-weighted residual.
The latest MO eigenvectors can change at each update. Transform the
operator and residual back to fixed coordinates before storing the
pair so residual inner products compare the same matrix components.

The [ROHF convergence checks](implement-scf-method.md#verify-the-method-through-its-entry-points)
exercise the model both with DIIS disabled and with DIIS enabled.
Compare physical energies and residuals under the same convergence
criteria. DIIS can use negative weights, so the energy can increase
between updates.
