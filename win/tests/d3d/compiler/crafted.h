// Containers a program puts together itself, with the sum in their header.
#pragma once
#include "compiler.h"
#include <math.h>

struct Part {
    string name;
    vector<BYTE> data;
};

inline void put(vector<BYTE> &bytes, unsigned w) { bytes.insert(bytes.end(), (BYTE *)&w, (BYTE *)&w + 4); }

// MD5's rounds over `bytes`, whose end is laid out in Direct3D's own way: the
// size in bits comes first in the last block, and again at its end.
inline void seal(vector<BYTE> &all) {
    static const int TURN[4][4] = {{7, 12, 17, 22}, {5, 9, 14, 20}, {4, 11, 16, 23}, {6, 10, 15, 21}};
    const vector<BYTE> body(all.begin() + 20, all.end());
    const unsigned size = unsigned(body.size()), whole = size / 64 * 64, rest = size - whole;
    vector<BYTE> last;
    if (rest < 56) put(last, size * 8);
    last.insert(last.end(), body.begin() + whole, body.end());
    last.push_back(0x80);
    while (last.size() % 64) last.push_back(0);
    if (rest >= 56) {
        last.resize(last.size() + 64);
        memcpy(&last[last.size() - 64], &(const unsigned &)(size * 8), 4);
    }
    const unsigned end = size * 2 | 1;
    memcpy(&last[last.size() - 4], &end, 4);
    vector<BYTE> blocks(body.begin(), body.begin() + whole);
    blocks.insert(blocks.end(), last.begin(), last.end());
    unsigned h[4] = {0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476};
    for (size_t at = 0; at < blocks.size(); at += 64) {
        unsigned a = h[0], b = h[1], c = h[2], d = h[3];
        for (int i = 0; i < 64; i++) {
            const int round = i / 16;
            const unsigned f = round == 0 ? (b & c) | (~b & d) : round == 1 ? (d & b) | (~d & c) : round == 2 ? b ^ c ^ d : c ^ (b | ~d);
            const int from = round == 0 ? i : round == 1 ? (5 * i + 1) % 16 : round == 2 ? (3 * i + 5) % 16 : 7 * i % 16;
            const unsigned k = unsigned(floor(fabs(sin(double(i + 1))) * 4294967296.0));
            const unsigned next = b + _rotl(a + f + k + word(blocks.data(), at + 4 * from), TURN[round][i % 4]);
            a = d, d = c, c = b, b = next;
        }
        h[0] += a, h[1] += b, h[2] += c, h[3] += d;
    }
    memcpy(&all[4], h, 16);
}

inline vector<BYTE> container(const vector<Part> &parts) {
    vector<BYTE> all = {'D', 'X', 'B', 'C'}, bodies;
    all.resize(20);
    size_t size = 32 + 4 * parts.size();
    vector<unsigned> places;
    for (const Part &p : parts) {
        places.push_back(unsigned(size + bodies.size()));
        bodies.insert(bodies.end(), p.name.begin(), p.name.end());
        put(bodies, unsigned(p.data.size()));
        bodies.insert(bodies.end(), p.data.begin(), p.data.end());
    }
    put(all, 1), put(all, unsigned(size + bodies.size())), put(all, unsigned(parts.size()));
    for (unsigned place : places) put(all, place);
    all.insert(all.end(), bodies.begin(), bodies.end());
    seal(all);
    return all;
}

// The parts of a container somebody else made.
inline vector<Part> parts_of(const BYTE *b, size_t) {
    vector<Part> parts;
    for (unsigned i = 0; i < word(b, 28); i++) {
        const BYTE *at = b + word(b, 32 + 4 * i);
        parts.push_back({string((const char *)at, 4), vector<BYTE>(at + 8, at + 8 + word(at, 4))});
    }
    return parts;
}
