# EVE-RS

A re-implementation of the Eve Online server in rust. Entirely meant for research purposes only. (utilizing EveJS as a base)

**This is an unofficial fan project.** It is not affiliated with or endorsed by CCP Games. EVE Online and all related trademarks belong to CCP. No CCP files or game data are included.

**Please check out the Github wiki for in-depth details on everything currently built thus far!**

## Why?

I wanted to build a space simulation using bots within an eve world to play around with in single player. EveJS and the bot addons took up heaps of resources and RAM, and even just 500 - 1000 bots caused problems. 

This server architecture will be designed **with bot support in mind from the beginning.** Things will be built for multithreaded performance. 

## Proposed Features
- Bot support from the beginning
    - A realistic goal is to have around 1,000 - 5,000 for players with moderate to decent computers, with a stretch goal of 15,000 bots for solid hardware.
- RAM improvements
    - Rust has no garbage collector. Its ownership and borrowing rules should improve the RAM usage drastically for users, allowing people to multibox to their heart's content.
- Mod support built in
    - Exposed helpers and a mods folder will allow people to easily develop mods, addons, or tools for eve-rs. With load-order control through a launcher.
- Custom GUI support
    - Alongside mod support, you'll be able to add in custom GUIs for your mods to make using them much easier.

## AI and Agentic Programming Stance
AI and Agents aren't going away, and they improve development speed quickly... that being said, if you are going to contribute, please build code that is human readable, and clean. Even I am using agents to help analyze code and will eventually use them to develop, but code cleanliness is the number one priority!