import importlib
import sys

COMMANDS = {
    "studio": "Ouvre l'atelier dans le navigateur : données, entraînements, notes, essais",
    "check": "Vérifie l'installation : GPU, librairies, passerelle, prompts de l'app, données",
    "generate": "Fait écrire des exemples par le modèle professeur, relus sans leur plan par deux modèles",
    "label": "Fait écrire la référence des exemples venus d'ailleurs, sûre quand deux modèles s'accordent",
    "train": "Entraîne le module LoRA sur les fonctions de l'app, ou reprend un entraînement",
    "evaluate": "Note des modèles sur les exemples gardés pour le test",
    "board": "Affiche le classement, ou promeut un modèle champion d'une fonction",
    "bulletin": "Dit si un modèle est prêt pour l'app, et pourquoi, face aux gros modèles",
    "try": "Montre ce que des modèles répondent sur ton propre texte",
    "package": "Prépare un modèle pour l'app, avec sa fiche de poste",
    "serve": "Fait répondre un modèle à l'adresse qu'appelle le build de test de l'app",
    "pack": "Met le dernier point de sauvegarde dans un .zip, pour le passer sans Hugging Face",
    "unpack": "Installe un .zip reçu d'un collègue, avant « run train --resume »",
}


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in COMMANDS:
        print("Usage : run <commande> [options]\n")
        for name, description in COMMANDS.items():
            print(f"  {name:<9} {description}")
        print("\nAide d'une commande : run <commande> --help")
        sys.exit(1)
    importlib.import_module(f"notitia_train.{sys.argv[1]}").main(sys.argv[2:])


if __name__ == "__main__":
    main()
