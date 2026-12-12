#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# The compiler the release is built with, put on a GitHub runner (the release workflow's step). Never on a person's Mac:
# it installs into Homebrew. Rust 1.98.1 as Homebrew bottled it, with the LLVM 22.1.8 that build of rustc is linked to
# (Homebrew's own bottles, fetched from its package store by their sha256, so it is these bytes or nothing): the
# compiler of the Mac that made Version 1.5. rustc's code is its LLVM's, and the standard library's paths in the
# program are its install's, so another build of 1.98.1 (rustup's, with Rust's own LLVM) makes another program.
set -e
[ "$GITHUB_ACTIONS" = true ] || { echo "toolchain.sh: for a GitHub runner only (it installs into Homebrew)" >&2; exit 1; }
llvm=a321c5b4ac3657f54fab8fe455146c9f15c0b4f074983c822dba955fb04e0840   # llvm@22 22.1.8, bottle rebuild 2, arm64_tahoe
rust=409411d3aacd29a2528ca290f5fbbaca4acb2f1db8fa44c3d30480c30e79231b   # rust 1.98.1, bottle rebuild 1, arm64_tahoe
here=$(mktemp -d)
fetch() { # <the package's place in the store> <sha256> <the bottle's file name>
  curl -fsSL --retry 3 -H "Authorization: Bearer QQ==" -o "$here/$3" "https://ghcr.io/v2/homebrew/core/$1/blobs/sha256:$2"
  echo "$2  $here/$3" | shasum -a 256 -c - >/dev/null || { echo "toolchain.sh: $3 is not the pinned bottle ($2)" >&2; exit 1; }
  echo "toolchain.sh: $3, sha256 $2" >&2
}
fetch llvm/22 $llvm llvm@22--22.1.8.arm64_tahoe.bottle.2.tar.gz
fetch rust $rust rust--1.98.1.arm64_tahoe.bottle.1.tar.gz
# The bottles' own dependencies are left to these two lines on purpose: Homebrew would otherwise bring today's llvm@22
# in place of the pinned one. cargo's libraries (its downloads and git) are today's; they do not reach the program.
brew install --quiet --ignore-dependencies "$here/llvm@22--22.1.8.arm64_tahoe.bottle.2.tar.gz"
brew install --quiet libgit2 libssh2 sqlite pkgconf zstd
brew install --quiet --ignore-dependencies "$here/rust--1.98.1.arm64_tahoe.bottle.1.tar.gz"
rm -rf "$here"
bin=$(brew --prefix)/opt/rust/bin
"$bin/rustc" -vV >&2
"$bin/rustc" -vV | grep -qx 'release: 1.98.1' && "$bin/rustc" -vV | grep -qx 'LLVM version: 22.1.8' \
  && "$bin/rustc" -vV | grep -qx 'commit-hash: 48a229ceaefd4985c50990b14116b6d856af0985' \
  || { echo "toolchain.sh: not the pinned rustc" >&2; exit 1; }
"$bin/cargo" -V >&2
echo "toolchain.sh: rustc's sysroot $("$bin/rustc" --print sysroot)" >&2
[ -n "$GITHUB_PATH" ] && echo "$bin" >> "$GITHUB_PATH"
