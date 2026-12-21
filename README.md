[![Made in Ukraine](https://img.shields.io/badge/made_in-Ukraine-ffd700.svg?labelColor=0057b7)](https://stand-with-ukraine.pp.ua) ![License](https://img.shields.io/badge/license-GPL-blue) ![Linux](https://img.shields.io/badge/gnu-linux-yellow) 
[![Stand With Ukraine](https://raw.githubusercontent.com/vshymanskyy/StandWithUkraine/main/banner-direct-single.svg)](https://stand-with-ukraine.pp.ua)

![Logo](https://raw.githubusercontent.com/dejuri/rad/main/logo.png)

# rad
rad is a source-based package manager designed for Radian GNU/Linux and other LFS-based (GNU/Linux From Scratch) GNU/Linux systems; it utilizes easy-to-edit package headers in TOML format. rad enables the creation of overlays and offers flexibility in package editing. This is actually LFS level of flexibility

For me, i think you should not entirely trust any package repository. Actually we all know what one time happened on AUR repository. So just be careful. Remember: repositories are controlled by others, not always by you. This can sometimes lead to problems with drivers, libraries, and other stuff, as the contents of each repository are shaped by the subjective views and decisions of its maintainer. And if we look in this way, rad is more flexible that portage, as it gives to you possibility to edit repository in very simple way

So OK, rad is not a regular package manager. This utility helps to built your own repository, manage package versions and files, like a regular package manager. It solves the issue of untrust for centralized repository, and solves LFS issue of the system upgrading pain. And still rad usually manages system packages built from source using TOML package headers, and of course rad can install binaries, because the toml headers are almost a scripts, a little bit easier

rad is abbreviation for Radian Automated TOML-packages Handler, though it is "rath"

When it combines with Slavic God Radogost, who is the God of trade and seafaring,
even easier to call it just rad

It stays for managing system packages, user ones is better to manage with [nix](https://github.com/NixOS/nix) or other one package manager which doesn't corrupt system directories

Actually, i have a subjective position and views about this topic, about repositories and much stuff. But you better know why you are reading this, don't you? If you are interested in this, read more below

## Installing GNU hello with rad
https://github.com/user-attachments/assets/90540c83-8064-471c-ba42-5f467e151ce9

## Dependencies
If you do use LFS, you maybe have got most of those dependencies, but be sure you've got everything, otherwise you'll get an error one day.
* `cargo` (building rad and runtime)
* `make` (runtime)
* `cmake` (runtime)
* `meson` (runtime)
* `ninja` (runtime)
* `pip` (runtime)
* `tar` (runtime for unpacking tarballs)
* `unzip` (runtime for non-tar archives)
* `git` (runtime)
* `sh` (runtime, can be symlink on other POSIX shell)
* `wget` (runtime)
* `which` (runtime, for rad could in checking own dependencies in --info)
## Installation
Make sure you have installed runtime dependencies

At the first clone rad with git

```sh
git clone https://github.com/dejuri/rad.git Rad
```
Then change directory to just cloned project

```sh
cd Rad
```

Build it with cargo (you might want to firstly execute `cargo update`)

```sh
cargo build --release
```

Then install rad into the system (execute as root)

```sh
cp ./target/release/rad /usr/bin
```

Now you have to create the configuration file (`/etc/rad/config.toml`), or just copy the example one and edit it (as root)

```sh
mkdir /etc/rad -p
cp ./examples/config.toml /etc/rad/
```

Rad is installed now. Check if all of runtime dependencies are seen by rad (look at DEPENDENCIES section)

```sh
rad -I
```

That's all!

### P.S. If you want you can install rad from rad itself now

```sh
rad rad
```

## To get help of the usage
You should run `rad --help` firstly to see available arguments and how to use rad

## Examples
OK, you need now to understand how to describe own package. You can look for the examples in [repository](https://github.com/dejuri/radpkg), or look at this example of `tes3mp` package, it's pretty hard example, but here you could understand it better. Remember, they must be at `.toml` format, or rad won't find them

```toml
[package]
name = "tes3mp"
version = "0.8.1"
description = "TES3MP: multiplayer for OpenMW"
source = "https://github.com/TES3MP/openmw-tes3mp/archive/refs/tags/tes3mp-0.8.1.tar.gz"
sha256 = "0c22375e1add643fbd194d9dc609a152a8b868f6c264d0dd106f29cc0654f5f8"

[build]
system = "manual"
depends = "media-video/ffmpeg4,dev-games/openscenegraph,dev-games/mygui,sci-physics/bullet,media-libs/openal,dev-libs/boost,media-libs/sdl2-compat,dev-lang/luajit,net-libs/raknet-tes3mp,dev-qt/qtbase5,app-arch/lz4,app-arch/unshield,x11-libs/libXt,dev-games/tes3mp-corescripts"
build_commands = [
'''
sed -i 's/addr((void\*)(addr))/addr(addr)/' apps/openmw-mp/Script/Types.hpp
sed -i '1i #include <list>' apps/openmw/mwstate/charactermanager.hpp
cmake -S . -B build -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=$PREFIX \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCMAKE_POLICY_DEFAULT_CMP0167=NEW \
  -DCMAKE_CXX_FLAGS="-fpermissive -include cstdint -include algorithm -include limits -include cstring -include memory" \
  -DCMAKE_PREFIX_PATH="/opt/ffmpeg4;/opt/qt5" \
  -DCMAKE_INSTALL_RPATH="/opt/ffmpeg4/lib;/opt/qt5/lib" \
  -DDESIRED_QT_VERSION=5 \
  -DBUILD_OPENMW_MP=ON -DBUILD_OPENMW={use.openmw.BUILD_OPENMW} \
  -DBUILD_BROWSER={use.browser.BUILD_BROWSER} -DBUILD_LAUNCHER={use.launcher.BUILD_LAUNCHER} \
  -DBUILD_BSATOOL=OFF -DBUILD_ESMTOOL=OFF -DBUILD_ESSIMPORTER=ON \
  -DBUILD_OPENCS=OFF -DBUILD_WIZARD={use.wizard.BUILD_WIZARD} -DBUILD_MWINIIMPORTER=ON \
  -DBUILD_NIFTEST=OFF \
  -DRakNet_INCLUDES=$PREFIX/include/raknet \
  -DRakNet_LIBRARY_RELEASE=$PREFIX/lib/libRakNetLibStatic.a \
  -DRakNet_LIBRARY_DEBUG=$PREFIX/lib/libRakNetLibStatic.a
cmake --build build -j$RAD_CORES
'''
]
install_commands = [
'''
DESTDIR=$DESTDIR cmake --install build
'''
]

[use.wizard]
"BUILD_WIZARD" = ["ON", "OFF"]

[use.browser]
"BUILD_BROWSER" = ["ON", "OFF"]

[use.openmw]
"BUILD_OPENMW" = ["ON", "OFF"]

[use.launcher]
"BUILD_LAUNCHER" = ["ON", "OFF"]
```
Understand? And now if you created own packages repository, you can use them already without publishing somewhere and creating repository. This means you can just use local packages. How? In `/etc/rad/config.toml` you can add `overlays` massive in `[repo]` section. Just look:
```toml
# repo section of /etc/rad/config.toml
[repo]
url = "https://raw.githubusercontent.com/dejuri/radpkg/main/stable-13"
overlays = [
	"~/radpkg/overlay",
	"https://raw.githubusercontent.com/adolfAVGN/radpkg/main"
]
```
You should add local or hosted overlays! This is pretty nice. But don't forget, it must contain `packages.index` in it. Use this script to generate it fast
```sh
#!/bin/sh
# this is gen-index.sh for generating packages index
find . -mindepth 2 -maxdepth 2 -name '*.toml' \
  | sed 's|^\./||; s|\.toml$||' \
  | sort > packages.index
```

How to create a local overlay? Here, it is pretty easy
```sh
mkdir -p ~/.rad/overlays/ # it is not necessary to make the same directory, it could be in ~/radolf or something
cd ~/.rad/overlays/
```
Then, you should clone repository of rad packages, because it already has bunch of packages, why would you write own nVidia drivers package? :)
```sh
git clone https://github.com/dejuri/radpkg radolf # as example
cd radolf/stable-13
```

Now you have the overlay, you can change packages here of default 'radpkg' repository. Run `ls` to see what categories are here
If some packages you don't want to edit, better to remove them for not updating them manually, i sometimes update package headers in repository

If you remove or add new packages in the overlay, be sure to run
```sh
./gen-index.sh
```

This will generate packages.index. This is necessary for rad to search packages in categories. So don't forget this
And after all of these work, you need to add overlay in configuration file, then rad will use it (as root of course)
```toml
[repo]
overlays = [
	"~/.rad/overlays/radolf/stable-13"
]
```

So now you understand that you can do overlays very easily. Also if you did it you can tell me, maybe i should correct something :)

But if you don't want overlay, if the basic repo is enabled in configuration file, you already can use it. Try do (as root)
```sh
rad --sync
```
Then the package index will be downloaded and used. Try to check info about some package (can be done as default non-root user)
```sh
rad -P <atom>
```
This will give you info for your package, if you see this package and rad give information about local package, you can use it. Try to install it (as root)
```sh
rad <atom>
```
That's all, if no errors, you've installed your package. Now rad remember the installed files of package by the register, you can view
```sh
cat /var/lib/rad/installed/<atom>
```
You will get the list of installed files. It also supports symlinks, don't worry about it.

Rad, like other basic package managers, can remove installed package (as root)
```sh
rad -C <atom>
```
## Issues
If you encounter a problem or find any errors, please create a [new issue](https://github.com/dejuri/radpkg/issues/new) and describe what happened — I will review it 

## What now?
You better know why you've installed it. Remember, the code is open, i think you have rights to know what are you installing, yes?

OK, so what now, you can create your repository of packages, install it, and rad will control it, it is good. This is the stability.

You can just make a system built with rad, a Radian, and i have a project and done some progress. I use it on desktop but it is a hard experience sometimes, don't forget that it is an experimental project for now. But still, good luck, Comrade, do what you find needed in this

## Contact
Also, if you are interested in this project, i may need your help, because i work at this alone and this takes pretty much time. You can contact me there:

* Telegram: https://t.me/bloha_e25
* Or mail: thyripgn@protonmail.com

## License

[GPL 3.0](https://choosealicense.com/licenses/gpl-3.0/)
