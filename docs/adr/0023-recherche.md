# ADR 0023 : l'index de recherche, un fichier scellé par réunion, nommé par ce dont il est fait

| | |
| --- | --- |
| Statut | Proposée le 15 décembre 2026, acceptée à la fusion de sa PR |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-157 (#405), première des trois tâches de T-60 (#191) |

## Contexte

L'onglet Recherche tourne en Kotlin, sur des exemples. Chaque question recalcule les vecteurs de tous les passages (#180), et l'ordinateur n'a aucune recherche. Les questions ont besoin d'un index que le cœur garde sur le disque. Il doit être construit une fois, refait seulement quand le texte ou le moteur change, chiffré et exclu des sauvegardes (règles produit 1 et 3).

Trois contraintes pèsent :
- **Aucun moteur d'embedding en release** avant T-105. En debug, la gateway en prête un.
- **Un seul fil de traitement**, qui fait un appel de moteur par pas (ADR 0012).
- **Un appel d'un moteur prêté par l'app ne se coupe pas** : il dure jusqu'au délai de la gateway, 60 s au plus.

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Un fichier par réunion | `<id>.<empreinte>.search`, à côté de la réunion. Supprimer une réunion supprime sa recherche, et un fichier abîmé ne casse que lui |
| 2 | L'empreinte | 16 chiffres hexadécimaux du SHA-256 de cinq choses : le nom du moteur, la version du fichier, la version des passages, le tampon de la marque `recording` et les lignes retapées. Elle se calcule en mémoire, sans rien déchiffrer. Lister le dossier dit donc quelles réunions sont indexées : le dossier tient lieu de manifeste |
| 3 | Ce qui change l'empreinte | Tout chemin qui change le texte : une fenêtre entendue, une réécoute, une fusion du lien qui apporte d'autres lignes, une ligne retapée, un autre moteur. Le nom attendu change alors, et l'ancien fichier n'est plus lu. Aucun effacement n'est à faire sur chaque chemin, donc aucun ne peut être oublié |
| 4 | Ce qui ne la change pas | Le nom donné à un locuteur (le passage garde l'étiquette brute de la ligne), le titre, et ce que l'auteur d'une marque avait vu, qui change avec une synchronisation sans changer une ligne |
| 5 | Le sceau | `notitia search 1`, avec la marque `NTTSRCH1`. L'identifiant et l'empreinte entrent dans la donnée authentifiée : un fichier renommé ne s'ouvre pas. Il est écrit, vidé sur le disque puis renommé, comme une réunion. Le témoin est `core/tests/fixtures/search-sealed-v1.search` |
| 6 | Le contenu | La longueur de l'en-tête (4 octets), puis l'en-tête en JSON : `{"version":1,"engine","dimensions","passages":[{"atMs","speaker","text"}]}`. Viennent ensuite les vecteurs, ramenés à une longueur de 1, avec un octet signé par dimension (× 127). Un fichier dont les vecteurs ne tiennent pas exactement dans ses passages, ou qui dit plus de 4 096 dimensions, est refusé |
| 7 | Les passages | Le texte que l'utilisateur lit, retapé s'il l'a été. Les lignes qui ne disent rien sont écartées. Un passage fait environ 80 mots, sans jamais couper une ligne ni mêler deux locuteurs, et il part de sa première ligne |
| 8 | Le travail « indexer » | Le dernier de `next`. Il couvre les réunions gardées ici, enregistrées ici ou reçues, hors corbeille, transcrites en entier. Il n'est proposé qu'avec une clé et un moteur d'embedding, et seulement quand rien n'est enregistré : un appel prêté qu'on ne peut pas couper retiendrait le texte en direct |
| 9 | Par lots | 16 passages par appel, un appel par pas. Les vecteurs déjà faits restent sur le fil d'un pas à l'autre |
| 10 | Les vecteurs repris | Un passage dont le fichier d'avant, du même moteur, tient le texte reprend son vecteur. Retaper une ligne refait un passage, pas cent. Une réunion où rien n'a été dit reçoit un fichier sans passage, sans aucun appel |
| 11 | Le cycle de vie | `Store::remove` efface tous les `<id>.*.search`. Le lancement efface ceux dont la réunion est partie. Un nouveau fichier remplace les autres de la même réunion. L'écriture se fait sous le verrou des écritures, et seulement si la réunion est encore gardée. Le lien ne l'envoie jamais : son inventaire se fait par identifiants |

Les échecs :

| Cas | Ce qui se passe |
| --- | --- |
| Le moteur n'est pas disponible | Il attend la prochaine offre de l'app. Les vecteurs faits sont gardés |
| Le moteur rate le lot, dit `stopped` sans qu'on l'ait arrêté, ou rend des vecteurs faux (nombre, taille, valeur qui n'est pas un nombre, vecteur nul) | L'index de la réunion attend le prochain lancement, ou un autre texte. Aucune marque ne dit qu'une recherche a échoué, et redemander à chaque tour ferait un appel par tour à la gateway. Le reste du travail sur la réunion continue : un index raté ne retient ni sa transcription ni son compte rendu |
| Le fichier ne s'écrit pas | Pareil : l'index attend le prochain lancement, et le moteur n'est appelé qu'une fois |
| Le fichier de la réunion ne se lit pas | La réunion entière attend le prochain lancement, comme pour tout autre travail |
| La réunion est supprimée pendant l'appel | L'appel est arrêté, et rien n'est écrit |

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Un seul index pour toutes les réunions | Un fichier abîmé casserait toute la recherche, et retaper une ligne réécrirait 300 réunions |
| Effacer l'index à chaque changement des lignes, comme le prévoyait la fiche I | Chaque chemin devrait y penser. La fusion du lien l'oubliait, et l'index serait resté périmé. Le nom du fichier le fait seul |
| Des vecteurs en nombres à virgule | Quatre fois plus gros, pour un même ordre des passages à la précision d'une recherche |
| Indexer pendant un enregistrement | Un appel prêté qu'on ne peut pas couper figerait le texte en direct jusqu'à 60 s |
| Mettre le nom des locuteurs dans l'empreinte | Renommer quelqu'un réécrirait l'index de la réunion |
| Hacher la marque `recording` entière | Ce que son auteur avait vu change avec une synchronisation qui ne change aucune ligne |

## Conséquences

- **Règle produit 1** : en debug, la gateway reçoit le texte de chaque réunion gardée, en arrière-plan. Cela vaut pour tout l'arriéré au premier lancement, puis pour chaque réunion reçue de l'ordinateur. Cela reste dans l'usage admis de la gateway de debug, qui reçoit déjà l'audio. La release n'envoie rien.
- À 384 dimensions, 100 passages pèsent 38 Ko de vecteurs, plus leur texte.
- Le fil liste le dossier une fois au lancement, puis tient la liste lui-même.
- Un fichier qui ne s'ouvre plus, à la bonne empreinte, compte comme indexé tant que le texte ne change pas.

## Ce qui reste ouvert

- T-158 (#406) ajoute ici la recherche par mots, les questions, leurs événements dans le pont et la mesure sur 300 réunions. Une question qui trouve un fichier qui ne s'ouvre plus le retire, pour que le fil le refasse.
- Le nom d'un moteur fait son identité : une gateway qui change de modèle sous le même nom garde les vecteurs d'avant.
