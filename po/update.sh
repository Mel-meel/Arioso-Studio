#!/bin/sh
# This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
# It comes with no warranty.
# If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

# Brings the catalogues up to date with the texts of the code.
# It needs the tools of gettext: xgettext, msginit, msgmerge and msgfmt.
#
#     po/update.sh        update all the catalogues
#     po/update.sh de     also create the catalogue of German, with nothing translated yet
#
# After an update, the texts to translate are empty, and the texts to check have the mark `fuzzy`.
# The studio shows both in English until they are translated and the mark is removed.

set -eu
cd "$(dirname "$0")/.."

texts=$(mktemp)
trap 'rm -f "$texts"' EXIT

xgettext --language=Rust --from-code=UTF-8 --add-comments=Translators \
    --keyword --keyword=tr --keyword='say!' --keyword='say_n!:1,2' --keyword=tr_n:1,2 --keyword=tr_in:1c,2 \
    --add-location=file --package-name=arioso-studio --copyright-holder='The Arioso project' \
    --output="$texts" src/*.rs

for language in "$@"; do
    if [ ! -e "po/$language.po" ]; then
        msginit --no-translator --input="$texts" --locale="$language" --output-file="po/$language.po"
        echo "Add this language to CATALOGUES in src/language.rs."
    fi
done

for catalogue in po/*.po; do
    # A text that the code does not have any more is not kept.
    msgmerge --quiet --update --backup=none --no-fuzzy-matching "$catalogue" "$texts"
    msgattrib --no-obsolete --output-file="$catalogue" "$catalogue"
    printf '%s: ' "$catalogue"
    msgfmt --check --statistics --output-file=/dev/null "$catalogue"
done
