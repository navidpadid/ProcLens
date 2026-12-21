let
  pkgs = import <nixpkgs> { };
in
pkgs.callPackage ./packaging/nix/package.nix { }