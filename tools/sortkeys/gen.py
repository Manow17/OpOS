"""Turns weights.txt (LCMapStringEx en-US sort keys of single characters,
measured on Windows by keys.c: build it with MSVC and run it on Windows,
`keys.exe > weights.txt`) into the weight table at the end of
win/rtl/src/nls/collate.rs.

A development tool; its output is committed. Run:
python tools/sortkeys/gen.py tools/sortkeys/weights.txt table.rs
"""
import sys

rows = []
for line in open(sys.argv[1]):
    parts = line.split('|')[0].split()
    c = int(parts[0], 16)
    key = [int(x, 16) for x in parts[1:]]
    assert key[-1] == 0
    sections = []
    cur = []
    for b in key[:-1]:
        if b == 1:
            sections.append(cur)
            cur = []
        else:
            cur.append(b)
    sections.append(cur)
    primary, diac, case, extra, special = sections
    assert not extra
    n = len(primary) // 2
    if n == 0:
        if special:
            assert special[0] == 0xFF and special[1] == 0xFF and special[3] == 0x12 and len(special) == 4, line
            rows.append((c, 'S', special[2]))
        else:
            rows.append((c, 'I', None))
        continue
    assert not special, line
    diac = diac + [2] * (n - len(diac))
    case = case + [2] * (n - len(case))
    elems = [(primary[2 * i], primary[2 * i + 1], diac[i], case[i]) for i in range(n)]
    assert n <= 2, line
    rows.append((c, 'E', elems))

rows.sort()
out = []
out.append('/// Sort weights of single characters, measured on Windows (LCMapStringEx,')
out.append('/// en-US, LCMAP_SORTKEY): U+0001-U+017F and the other characters of code')
out.append('/// page 1252. Generated from the measurements; see the module comment.')
out.append('pub(super) const WEIGHTS: &[(u16, W)] = &[')
for c, kind, v in rows:
    if kind == 'I':
        out.append(f'    (0x{c:04X}, W::Ignore),')
    elif kind == 'S':
        out.append(f'    (0x{c:04X}, W::Special(0x{v:02X})),')
    else:
        e = v
        if len(e) == 1:
            a = e[0]
            out.append(f'    (0x{c:04X}, W::One([0x{a[0]:02X}, 0x{a[1]:02X}, 0x{a[2]:02X}, 0x{a[3]:02X}])),')
        else:
            a, b = e
            out.append(f'    (0x{c:04X}, W::Two([0x{a[0]:02X}, 0x{a[1]:02X}, 0x{a[2]:02X}, 0x{a[3]:02X}], [0x{b[0]:02X}, 0x{b[1]:02X}, 0x{b[2]:02X}, 0x{b[3]:02X}])),')
out.append('];')
open(sys.argv[2], 'w', newline='\n').write('\n'.join(out) + '\n')
print(len(rows), 'entries')
