#!/bin/sh
# Runs tools/hooks/pre-commit against staged probe files and checks pass / stop for each case.
# Restores every touched file and the index afterwards. Run from the repo root with a clean tree:
#   sh tools/hooks/test-pre-commit.sh
# Exit 0 = every case as expected.

set -u
root=$(git rev-parse --show-toplevel) || exit 1
cd "$root" || exit 1
if [ -n "$(git status --porcelain)" ]; then echo "needs a clean tree (git status)"; exit 1; fi

RS=crates/ours-actor/tests/campus.rs        # one of ours
UP=crates/flyff-common/src/lib.rs           # upstream's
WEB=web/src/ours/sync/simClock.ts            # a web file prettier checks
UNK=web/src/ui/tools/gen_catalog.py          # a web file prettier does not know
bak=$(mktemp -d)
for f in $RS $UP $WEB $UNK; do mkdir -p "$bak/$(dirname "$f")"; cp "$f" "$bak/$f"; done
restore() { git reset -q; for f in $RS $UP $WEB $UNK; do cp "$bak/$f" "$f"; done; }
trap 'restore; rm -rf "$bak"' EXIT

bad=0
# strip every trailing newline of a file (byte-exact, python for portability)
nofinal() { python -I -c "import io,sys;p=sys.argv[1];s=io.open(p,encoding='utf-8',newline='').read().rstrip('\n');io.open(p,'w',encoding='utf-8',newline='').write(s)" "$1"; }

case_() { # name expected(pass|stop) [PATH override]
    if [ -n "${3:-}" ]; then PATH="$3" sh tools/hooks/pre-commit > "$bak/out" 2>&1; else sh tools/hooks/pre-commit > "$bak/out" 2>&1; fi
    code=$?
    got=pass; [ "$code" -ne 0 ] && got=stop
    mark=ok; [ "$got" != "$2" ] && { mark=WRONG; bad=1; }
    printf '%-5s %-58s expect %-4s got %s\n' "$mark" "$1" "$2" "$got"
    [ "$mark" = WRONG ] && sed 's/^/        /' "$bak/out"
    restore
}

printf '\n// clean comment\n' >> $RS; git add $RS;                                   case_ "R0 ours .rs, clean change" pass
printf '\nfn   probe( ){let x=1;}\n' >> $RS; git add $RS;                           case_ "R1 ours .rs, mis-formatted" stop
printf '\nfn probe( {\n' >> $RS; git add $RS;                                       case_ "R2 ours .rs, does not parse" stop
nofinal $RS; git add $RS;                                                           case_ "R3 ours .rs, no final newline" stop
printf '\n\n' >> $RS; git add $RS;                                                  case_ "R4 ours .rs, extra blank lines at the end" stop
printf '\nfn   probe( ){let x=1;}\n' >> $UP; git add $UP;                           case_ "R5 upstream .rs, mis-formatted (not ours to format)" pass
printf '\nexport const   probe = {a:1,b:2}\n' >> $WEB; git add $WEB;                case_ "W1 web, mis-formatted" stop
nofinal $WEB; git add $WEB;                                                         case_ "W2 web, no final newline" stop
nofinal $WEB; git add $WEB; printf '\n// unstaged\n' >> $WEB;                       case_ "W3 web, no final newline staged, unstaged edit on top" stop
printf '\n// staged ok\n' >> $WEB; git add $WEB; printf 'export const   m={a:1}\n' >> $WEB; case_ "W4 web, staged clean, unstaged mess on top" pass
printf '\nexport const   m={a:1}\n' >> $WEB; git add $WEB; cp "$bak/$WEB" $WEB;      case_ "W5 web, staged mess, working copy cleaned after" stop
printf '\n# staged\n' >> $UNK; git add $UNK; printf '# unstaged\n' >> $UNK;          case_ "W6 web, unknown file type with unstaged edit on top" pass
printf '\nexport const = ;\n' >> $WEB; git add $WEB;                                case_ "W7 web, syntax error" stop
nodir=$(dirname "$(command -v node)"); nopath=$(printf '%s' "$PATH" | tr ':' '\n' | grep -vxF "$nodir" | paste -sd:)
printf '\n// clean\n' >> $WEB; git add $WEB;                                        case_ "W8 web, node not on PATH" stop "$nopath"

[ "$bad" -eq 0 ] && echo "all cases as expected" || echo "SOME CASES WRONG"
exit $bad
