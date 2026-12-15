#!/usr/bin/env bats

@test "runtime: node-ldd resolves shared libraries and symbol versions for every ELF executable" {
  local exe missing found=0 failed=0
  shopt -s globstar dotglob
  for exe in /opt/pipeline_scheduler/install/**/*; do
    [[ -f "${exe}" && -x "${exe}" ]] || continue
    [[ "$(od -An -N4 -tx1 "${exe}")" == " 7f 45 4c 46" ]] || continue
    found=1
    LC_ALL=C run ldd "${exe}"
    missing="$(awk -v exe="${exe}" '
      /=> not found/ {print exe ": " $1; next}
      /not found/ {print (index($0, exe ": ") == 1 ? $0 : exe ": " $0)}
    ' <<<"${output}")"
    if [[ -n "${missing}" ]]; then
      echo "${missing}"
      failed=1
    elif [[ "${status}" -ne 0 ]]; then
      echo "${exe}: ${output}"
      failed=1
    fi
  done
  [[ "${found}" -eq 1 ]] || { echo "no ELF executables under /opt/pipeline_scheduler/install"; return 1; }
  [[ "${failed}" -eq 0 ]]
}
