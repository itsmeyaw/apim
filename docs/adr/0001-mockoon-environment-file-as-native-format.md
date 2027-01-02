# Mockoon's environment file is our native format

We read and write Mockoon's environment JSON directly instead of defining our own format with an importer. A Mockoon user can then try the app on existing files and go back without losing data. The cost is that our data model must follow Mockoon's schema and its future migrations.
