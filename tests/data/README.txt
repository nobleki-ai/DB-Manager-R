sqlcipher4_sample.db   made by this program's own SQLCipher-4 writer (password: correct horse battery). It pins the file
                       format so later changes cannot break files that already exist. Recreate it with:
                       cargo test make_golden_fixture -- --ignored

To add a file made by DB Browser for SQLite (SQLCipher 4 defaults): save it here as dbbrowser_sqlcipher4.db and put its
password in dbbrowser_sqlcipher4.password (one line). The test db_browser_file_opens_when_present then runs on it.
