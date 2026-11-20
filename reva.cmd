@echo off
wsl -d Ubuntu-22.04 -- bash -lc "/home/kabraxking/reva/target/release/reva %*"
