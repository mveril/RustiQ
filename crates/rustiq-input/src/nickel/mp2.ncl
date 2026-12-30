{
  frozen_orbitals | std.contract.from_predicate (fun x =>
    std.is_number x && std.number.is_integer x && x >= 0 && x <= 9223372036854775807)
    | default = 0,
  memory_limit | (import "nickelfs:memory-limit.ncl") | default = "auto",
}
