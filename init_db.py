#!/usr/bin/env python
"""Initialize database before starting the application"""
import os
from app import app, db, User
from werkzeug.security import generate_password_hash


def init_db():
    """Initialize database and create admin user"""
    with app.app_context():
        db.create_all()
        print("Database tables created")
        
        # Create admin user if doesn't exist
        admin_username = os.getenv('ADMIN_USERNAME', 'admin')
        admin_password = os.getenv('ADMIN_PASSWORD', 'admin')
        
        if not User.query.filter_by(username=admin_username).first():
            admin = User(
                username=admin_username,
                password_hash=generate_password_hash(admin_password)
            )
            db.session.add(admin)
            db.session.commit()
            print(f"Admin user created: {admin_username}")
        else:
            print(f"Admin user already exists: {admin_username}")


if __name__ == '__main__':
    init_db()
