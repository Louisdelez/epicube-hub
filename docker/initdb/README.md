# Préparation du schéma Supabase

`prepare-supabase.sql` prépare le rôle applicatif déjà créé par l’opérateur. Les migrations
SQLx créent ensuite les tables dans `epicube_hub`, pas dans le schéma `public` partagé.
Ce répertoire n’est plus un initdb d’un second PostgreSQL : le Hub utilise le Supabase existant.
