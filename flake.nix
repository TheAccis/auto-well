{
	inputs = {
		nixpkgs.url = "github:nixos/nixpkgs/nixos-25.11";
		flake-utils.url = "github:numtide/flake-utils";
		rust-overlay.url = "github:oxalica/rust-overlay";
	};

	outputs = { self, nixpkgs, flake-utils, rust-overlay }:
		flake-utils.lib.eachDefaultSystem (system:
			let
				overlays = [ rust-overlay.overlays.default ];
				pkgs = import nixpkgs { inherit system overlays; };

				rust = pkgs.rust-bin.stable.latest.default.override {
					extensions = [ "rust-src" "rustfmt" "clippy" ];
					targets = [
						"wasm32-unknown-unknown"
						"x86_64-pc-windows-gnu"
						"x86_64-unknown-linux-musl"
					];
				};

			in {
				devShells.default = pkgs.mkShell {
					buildInputs = with pkgs; [
						# Rust
						rust
						rust-analyzer
						pkg-config
						lldb

						rsync
					];

					nativeBuildInputs = [ pkgs.pkg-config ];

					shellHook = ''
						export CMAKE_POLICY_VERSION_MINIMUM=3.31

						echo "🦀 Rust development environment activated!"
					'';
				};
			});
}