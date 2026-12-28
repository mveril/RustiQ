# Byte-size syntax and addressability checks are handled by the Rust input parser.
std.contract.from_predicate (fun value =>
  std.is_string value
  && (!std.string.contains "%" value
      || std.string.is_match "^\\s*0*([1-9][0-9]?|100)\\s*%\\s*$" value))
