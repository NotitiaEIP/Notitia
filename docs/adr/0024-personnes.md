# ADR 0024 : le cœur dit qui est qui, et chaque app colore les personnes comme lui

| | |
| --- | --- |
| Statut | Proposée le 17 décembre 2026, acceptée à la fusion de sa PR |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-162 (#416), première des cinq tâches de T-61 (#192) |

## Contexte

`DESIGN.md` (« Les locuteurs ») veut qu'une personne garde la même couleur partout, dans chaque réunion, compte rendu, action et recherche. Avant cette décision, trois apps en tenaient trois règles :

- **Le téléphone**, en Kotlin (`PersonColors`), suivait `DESIGN.md` : neuf couleurs, dans l'ordre où chaque prénom apparaît, de la réunion la plus ancienne à la plus récente. Il calculait la clé d'une personne (`personKey`) avec sa propre table d'accents.
- **L'ordinateur** colorait sept voix, réunion par réunion, sans rien suivre d'une réunion à l'autre.
- **La coque SwiftUI de l'iPhone** prenait six couleurs du système, choisies par le chiffre de « Locuteur 3 ».

La clé d'une personne était aussi écrite deux fois, en Rust et en Kotlin. Seules les paires de `board.json` les tenaient ensemble (ADR 0017, « Ce qui reste ouvert »). Et l'orthographe d'un prénom tapé (`knownSpelling`) n'existait que sur le téléphone : sur l'ordinateur, « clement » restait « clement » à côté de « Clément ».

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Une seule clé | `core/src/people.rs`. La règle de l'ADR 0017 (point 6) ne change pas : espaces repliés, minuscules, puis les lettres à marque de la même table. Le Kotlin perd `personKey` et sa table, et `board.json` perd ses paires |
| 2 | Le rang d'une personne | Les réunions se lisent de la plus ancienne à la plus récente : `startedAt`, puis l'identifiant, ce qui rend l'ordre total. Dans chacune, on lit les locuteurs dans l'ordre, puis les responsables des actions écrites. Une clé vue pour la première fois prend le rang suivant, modulo 9 (`PERSON_COLOURS`, le nombre de `DESIGN.md`). Le cœur donne un rang, jamais une couleur : la palette est celle du thème de chaque app, en clair et en sombre |
| 3 | Ce qui compte | Toutes les réunions que le cœur tient. Les exemples et la corbeille comptent, comme sur le téléphone jusqu'ici : jeter une réunion ne fait changer de couleur personne. La réunion qu'on enregistre compte aussi, mais elle ne nomme personne avant d'être finie. Un nom vide ou fait d'espaces n'est personne |
| 4 | `colours` | Chaque orthographe que les réunions tiennent, telle qu'elle est écrite, avec le rang de sa personne. Il sert aux vues qui mêlent les réunions : cartes de personne, responsables d'une action, sources d'une réponse |
| 5 | `meetings` | Pour chaque réunion qui nomme quelqu'un, `[{name, colour, otherSpellings?}]` : une entrée par personne, dans l'ordre de ses noms, avec la première orthographe de la réunion. Chacun garde son rang, sauf si une personne avant lui l'a déjà pris dans cette réunion : il prend alors le suivant libre. Au-delà de neuf personnes dans une réunion, les rangs reviennent, et les initiales départagent. `otherSpellings` donne les autres orthographes de la même personne dans la réunion, par exemple « Clement » écrit par le modèle à côté de « Clément » qui a parlé. Il n'apparaît que s'il en existe. Une app trouve ainsi le rang de n'importe quel nom de la réunion sans calculer de clé |
| 6 | Les prénoms proposés | Ceux de la liste d'une réunion, dans son ordre : ses locuteurs, puis ses autres responsables. Cette liste remplace `ownerChoices`. Un nom pris dans une autre réunion n'est jamais proposé (règle produit 4) |
| 7 | L'orthographe d'un responsable | `SetOwner` nettoie le prénom tapé, puis lui donne l'orthographe que la réunion a déjà pour la même clé. Il cherche d'abord dans les locuteurs, puis dans les responsables des autres actions. Le responsable de l'action elle-même n'est pas consulté : un nom mal écrit peut se réécrire. Un responsable reçu par le lien garde l'orthographe de l'appareil qui l'a écrit |
| 8 | L'événement `people` | La table entière. Au lancement, il passe avant `listed`. Ensuite, il passe avant un `listed` ou un `changed` qui change la table, et après un `removed`. Ainsi aucune app ne montre un nom sans sa couleur : un locuteur renommé n'apparaît jamais gris, et une réunion retirée ne garde jamais des visages gris le temps d'un événement |
| 9 | Ce qui le refait | Seulement un changement de l'ensemble des réunions, de leurs noms ou de leur début. Une fenêtre entendue, une coche ou un titre ne refont rien, et la table refaite n'est dite que si elle diffère de la dernière. La clé de chaque nom est gardée avec la réunion : refaire la table ne recalcule que celles de la réunion qui change. Rien n'est stocké (`DESIGN.md`) |
| 10 | Le pont | `core/tests/fixtures/bridge/people.json`, relu par les tests Rust, Kotlin (`BridgeContractTest`) et TypeScript (`wire.test.ts`). Les clés JSON sont triées, donc le témoin s'écrit toujours à l'identique |
| 11 | Le téléphone | La session publie la table. L'écran de lancement l'attend, comme il attend le tableau des actions : la liste ne s'ouvre jamais avec des visages gris. Une table vide la remplace si le cœur n'a pas pu ouvrir, ou si l'app n'a pas pu lire celle qu'il a dite : l'écran de lancement n'attend jamais pour rien. `PersonColors` ne calcule plus rien : il lit la table. Un nom que le cœur n'a pas dit, par exemple un prénom tapé et pas encore enregistré, prend la couleur neutre des actions sans responsable. Les aperçus, qui n'ont pas de cœur, colorent les exemples avec `samplePeople`, écrite à la main. `RustBoardTest` la tient égale à ce que le cœur calcule |
| 12 | L'iPhone et l'ordinateur | Les neuf couleurs de `DESIGN.md`, au rang du cœur. La coque SwiftUI colore le locuteur d'une ligne de transcription avec le rang de sa réunion, au lieu de lire le chiffre de son étiquette. L'ordinateur fait de même, au lieu de colorer une voix |

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Chaque app calcule ses couleurs, comme jusqu'ici | Trois règles et trois couleurs pour une même personne. Une correction se fait à un endroit et s'oublie aux autres |
| Le cœur donne une couleur plutôt qu'un rang | La couleur dépend du thème, clair ou sombre, et de la charte de chaque app. Le cœur rend des données, jamais du style |
| La liste d'une réunion portée par `changed` | Une réunion plus ancienne qui gagne un nom décale le rang de toutes les autres : c'est la table entière qui change |
| La clé avec chaque nom, et la couleur calculée par l'app | La règle « deux personnes d'une réunion n'ont jamais la même couleur » resterait écrite dans chaque app |
| Sortir la corbeille du calcul | Jeter une réunion ferait changer de couleur des personnes dans les autres |
| Suivre la voix ou l'étiquette du locuteur | Règle produit 4 : on suit le prénom écrit. Une étiquette brute (« Locuteur 2 ») reste donc sans couleur |
| N'envoyer que les réunions qui changent | Pas avant d'en avoir besoin (voir la mesure) : la table entière se garde simple et se dit rarement |

**Les écarts avec le Kotlin remplacé**, voulus :
- Les responsables entrent aussi dans la règle de la réunion. Un responsable qui n'a pas parlé ne partage plus la couleur d'un locuteur de la même réunion : `DESIGN.md` le dit de toutes les personnes.
- « Clément » et « clement » ne sont plus proposés tous les deux.
- À `startedAt` égal, l'identifiant départage, et non plus l'ordre de la liste.
- Le responsable de l'action elle-même n'impose plus son orthographe : « clement » peut se réécrire « Clément ».

## Conséquences

- **Règle produit 1** : `People` et `Named` n'ont pas de `Debug` hors des tests. Aucun nom ne peut finir dans un journal.
- **Règle produit 4** : la table ne suit que le prénom écrit, réunion par réunion, et ne garde rien de la voix. Elle se refait à chaque lancement et n'est jamais stockée.
- Un nouvel événement au lancement, avant `listed` : les tests qui comptaient les événements du lancement en comptent un de plus.
- Les visages d'une carte du téléphone gardent leurs couleurs. Seule exception : le premier écart ci-dessus.
- Une personne qu'une réunion fait passer à la couleur suivante, parce qu'une autre de la réunion avait déjà la sienne, a cette couleur dans les vues de cette réunion : sa carte, son compte rendu, sa transcription. Dans les vues qui mêlent les réunions, comme l'onglet Actions, elle garde la sienne. Cela n'arrive qu'au-delà de neuf personnes en tout, et le premier écart le rend un peu plus fréquent.
- **Sur l'iPhone, les couleurs de la transcription changent** : les neuf de `DESIGN.md` remplacent six couleurs du système. Une étiquette brute n'a plus de couleur. C'est vérifié par le job `ios` de la CI seulement : l'équipe n'a pas encore de Mac pour le regarder.
- **Sur l'ordinateur, une étiquette brute n'a plus de couleur non plus.** Seule la palette des locuteurs change, et rien d'autre du style. T-146 (#377) passe l'app au violet de Notitia.

## La mesure

`cargo run --release --example board` fabrique des réunions de 2 à 6 locuteurs, pris dans une équipe de 12 prénoms et 60 invités, et de 8 ou 10 actions, presque toutes avec un responsable. Chaque réunion nomme environ neuf personnes, deux fois plus qu'une vraie. On mesure trois choses : la table faite au lancement (`People::of`), la taille de l'événement, et une première synchronisation. Dans celle-ci, la table est refaite et dite après chaque réunion reçue, car `changing` passe une fois par réunion. Son temps est majoré : il refait les clés de toutes les réunions, quand le cœur ne refait que celles de la réunion reçue. Le 17 décembre 2026, le médian de trente essais, et sur le Pixel celui de deux séries :

| | Ordinateur | Pixel 10 (Android 17) |
| --- | --- | --- |
| La table de 300 réunions (une année) | 1,1 ms, 78 Ko | 2,0 ms |
| La table de 3 000 réunions | 13,3 ms, 853 Ko | 25 ms |
| 300 réunions reçues une à une | 205 ms, 13 Mo dits en tout | 265 ms |
| 3 000 réunions reçues une à une | 20 s, 1,3 Go dits en tout | 36 s |

**Le seuil est dépassé.** Il avait été fixé avant de mesurer : 10 ms sur le Pixel et 300 Ko pour 3 000 réunions. Il est dépassé deux fois : 25 ms sur le Pixel, et 853 Ko, environ 430 Ko pour des réunions qui nommeraient moitié moins de monde. Pour une année, la table reste à 2 ms et 78 Ko. Une première synchronisation coûte en plus le carré du nombre de réunions reçues, puisque chacune redit la table entière. À l'échelle d'une année, cela reste supportable pour une synchronisation faite une fois par appareil relié. À dix fois cette échelle, non. Comme le plan de T-162 le prévoyait, une suite, T-167 (#421), n'enverra que les réunions dont la liste change, et dira la table une fois par synchronisation plutôt qu'à chaque réunion reçue.

## Ce qui reste ouvert

- T-167 (#421) : n'envoyer que ce qui change, et une fois par synchronisation (voir la mesure).
- L'app Mac (`macos/`) garde sa propre `SpeakerPalette`, choisie par l'étiquette, tant qu'elle ne lit pas le cœur.
