#!/bin/sh
# Маска логотипа для шапки окна из docs/branding/fasticreator/fasticreator.svg. Нужны rsvg-convert и ImageMagick.
set -eu
cd "$(dirname "$0")/../.."
rsvg-convert -w 192 -h 192 docs/branding/fasticreator/fasticreator.svg |
  magick png:- -alpha extract -depth 8 -strip -define pgm:format=raw \
    pgm:crates/fasticreator-ui/icons/logo/crab.pgm
