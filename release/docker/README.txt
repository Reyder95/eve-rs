EVE-RS (Docker)
================

A server for EVE Online that runs on your own computer. This is an early version: you can log in
and look through character creation, but you can't finish a character or enter the game yet. Development IS active though!!

This version runs the server in Docker. If you don't use Docker, get the native version instead.

What You Need:
===============

- 64-bit Windows.
- Docker Desktop, installed and running.
- Your own clean copy of the EVE Online client: Build 3724492. Completely separate from your real EVE Client.


Setup
=======

1. Unzip this folder somewhere you can write to. Such as Documents.
  - Don't save this to somewhere like Program Files.

2. Run Patch.bat and give it your client's folder.
  - It changes seven of the client's files, keeping the originals as .original.
  - Adds two Windows Firewall rules that keep the client off the internet.
    - Windows asks for permission to add the rules.
  - Do this before starting the server, since it also makes the certificates the server needs.

Note: Windows may warn that it doesn't know these programs, since they aren't signed. That's okay.

- If you have any concerns. The code is open source. Feel free to look at it.


How To Play:
=============

1. Launch Server.bat
  - This starts the local server and shows its log. The first time, it downloads the server.
2. Run Start.bat and enter how many clients you want to launch.
  - Just pressing Enter launches 1.
3. Log In
  - By default a new name creates an account. Passwords aren't checked. These settings can be adjusted
  in the server config.

Note: The server keeps running when you close its window. To stop it, run Stop.bat.


Settings:
==========

They're in the config folder, which appears the first time you run Patch.bat. After changing one,
run Stop.bat and then Server.bat.

config\server.json
  checkPasswords       Default: false | Checks the password upon logging in.
  autoCreateAccounts   Default: true | When a new name is entered, creates a new account.
  alphaClones          Default: false | Upon new account creation, makes users alpha clones.
  startingIsk          Default: 100000 | How much ISK a new character has.

config\start.json
  clientFolder         Default: "" | The source client Start.bat uses. Automatically filled in via Patch.bat

Note: Don't share config\certificates with anyone: it holds the private key your client trusts.


Your Accounts:
===============

They're in a Docker volume called eve-rs_data. Deleting that volume deletes
them. To copy the database out, open a terminal/command prompt in this folder, and run the
following commands with the server started:

  docker compose stop
  docker compose cp server:/data ./data-copy
  docker compose start


Moving To A New Version:
==========================

Run Stop.bat, then unzip the new version and copy your original config folder into the new version.
Your accounts carry over by themselves.


Reverting Client Patches:
==========================

Open a terminal/command prompt in this folder and run the following command, with your client's folder in the quotes:

  Patch.bat "ClientPath" --undo

  Example: Patch.bat "D:\Eve" --undo

It reverts the file changes and firewall rules.


License
========

AGPL-3.0, in LICENSE.txt. The source code is at https://github.com/Reyder95/eve-rs
The licenses of the libraries it uses are in the licenses folder.

EVE Online belongs to CCP. This project isn't made or approved by them, and comes with none of
their files. By using this application you are putting your account at risk. We do not condone the use
of public servers with this application. Please keep it to local hosting, or with a couple people at most.
