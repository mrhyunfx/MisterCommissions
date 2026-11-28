#!/usr/bin/env bash
# Calcula la siguiente versión semántica a partir de la última etiqueta vX.Y.Z y los commits desde entonces:
#   BREAKING CHANGE o "tipo!:" → mayor · "feat" → menor · cualquier otro → parche.
# Sin etiquetas previas se usa la versión de tauri.conf.json (primera publicación).
# Escribe version, tag y notes en $GITHUB_OUTPUT.
set -euo pipefail

last=$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --sort=-v:refname | head -n1 || true)
if [ -z "$last" ]; then
  version=$(node -p "require('./src-tauri/tauri.conf.json').version")
  range="HEAD"
else
  range="$last..HEAD"
  base=${last#v}
  IFS=. read -r major minor patch <<<"$base"
  log=$(git log --format='%s%n%b' "$range")
  if [ -z "$(git log --format=%H "$range")" ]; then
    echo "No hay commits nuevos desde $last; no se publica." >&2
    exit 1
  fi
  if grep -Eq 'BREAKING CHANGE|^[a-z]+(\([^)]*\))?!:' <<<"$log"; then
    major=$((major + 1)); minor=0; patch=0
  elif grep -Eq '^feat(\([^)]*\))?:' <<<"$log"; then
    minor=$((minor + 1)); patch=0
  else
    patch=$((patch + 1))
  fi
  version="$major.$minor.$patch"
fi
tag="v$version"

if git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null 2>&1; then
  echo "La etiqueta $tag ya existe; se evita una publicación duplicada." >&2
  exit 1
fi

notes=$(git log --no-merges --format='- %s (%h)' "$range" | { grep -v '\[skip release\]' || true; } | head -n 60)
{
  echo "version=$version"
  echo "tag=$tag"
  echo "notes<<__NOTES__"
  echo "## Cambios"
  echo "$notes"
  echo "__NOTES__"
} >>"${GITHUB_OUTPUT:-/dev/stdout}"
echo "Siguiente versión: $version"
