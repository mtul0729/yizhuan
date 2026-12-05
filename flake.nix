{
  description = "驿转（yizhuan）开发环境";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system: f (import nixpkgs { inherit system; })
        );

      common = pkgs: [
        pkgs.bash
        pkgs.bun
        pkgs.cargo
        pkgs.clippy
        pkgs.rustc
        pkgs.rustfmt
        pkgs.rsync
        pkgs.unzip
        pkgs.git
      ];

      androidTools =
        pkgs:
        let
          androidPkgs = import pkgs.path {
            inherit (pkgs.stdenv.hostPlatform) system;
            config.allowUnfree = true;
          };
          androidEnv = androidPkgs.callPackage "${androidPkgs.path}/pkgs/development/mobile/androidenv" {
            licenseAccepted = true;
          };
          androidSdk =
            (androidEnv.composeAndroidPackages {
              platformVersions = [ "35" ];
              buildToolsVersions = [ "35.0.1" ];
              platformToolsVersion = "37.0.3";
              includeNDK = true;
              ndkVersion = "30.0.16248370";
              includeEmulator = false;
              includeSystemImages = false;
              includeCmake = false;
            }).androidsdk;
          jdk = pkgs.jdk17;
          sdkRoot = "${androidSdk}/libexec/android-sdk";
          ndkRoot = "${sdkRoot}/ndk/30.0.16248370";
          ndkLib = "${ndkRoot}/toolchains/llvm/prebuilt/linux-x86_64/lib";
        in
        {
          inherit
            androidSdk
            jdk
            sdkRoot
            ndkRoot
            ndkLib
            ;
          packages = [
            androidSdk
            jdk
          ];
          env = {
            ANDROID_HOME = sdkRoot;
            ANDROID_SDK_ROOT = sdkRoot;
            ANDROID_NDK_HOME = ndkRoot;
            JAVA_HOME = "${jdk}";
            LIBCLANG_PATH = ndkLib;
          };
        };
    in
    {
      devShells = forAllSystems (pkgs: {
        # 日常 Web / CLI 开发。
        default = pkgs.mkShell {
          packages =
            (common pkgs)
            ++ [
              pkgs.chromium
              pkgs.curl
              pkgs.jq
            ];

          CHROME_PATH = "${pkgs.chromium}/bin/chromium";

          shellHook = ''
            if [ ! -d node_modules ]; then
              echo "train-transfer: 首次进入，请先运行 bun install" >&2
            fi
            echo "train-transfer dev shell: bun $(bun --version)"
            echo "train-transfer dev shell: rust $(rustc --version)"
          '';
        };

        # CI / 只构建：不拉浏览器，供 nix develop .#ci 使用。
        ci = pkgs.mkShell {
          packages = common pkgs;
        };

        # Android 打包环境；具体客户端方案尚未确定。
        android = pkgs.mkShell {
          packages = (common pkgs) ++ (androidTools pkgs).packages;
          inherit ((androidTools pkgs).env)
            ANDROID_HOME
            ANDROID_SDK_ROOT
            ANDROID_NDK_HOME
            JAVA_HOME
            LIBCLANG_PATH
            ;

          shellHook = ''
            if [ ! -d node_modules ]; then
              echo "train-transfer: 首次进入，请先运行 bun install" >&2
            fi
            echo "train-transfer android shell: SDK $ANDROID_HOME"
            echo "Java: $(java -version 2>&1 | head -1)"
          '';
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt-rfc-style);
    };
}
