// Upload Page JavaScript

let selectedFiles = [];

// Hide upload forms if limit reached
document.addEventListener('DOMContentLoaded', function() {
    if (typeof isValid !== 'undefined' && !isValid) {
        const uploadTabs = document.querySelector('.upload-tabs');
        const fileTab = document.getElementById('fileTab');
        const urlTab = document.getElementById('urlTab');
        const textTab = document.getElementById('textTab');
        
        if (uploadTabs) uploadTabs.style.display = 'none';
        if (fileTab) fileTab.style.display = 'none';
        if (urlTab) urlTab.style.display = 'none';
        if (textTab) textTab.style.display = 'none';
    }
});

// PIN Verification
async function verifyPIN() {
    const pin = document.getElementById('pinInput').value;
    if (!pin) {
        showNotification('Please enter PIN', 'error');
        return;
    }
    
    try {
        const response = await fetch(`/${sessionCode}/verify-pin`, {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json'
            },
            body: JSON.stringify({ pin: pin })
        });
        
        const result = await response.json();
        
        if (result.success) {
            currentPin = pin;
            document.getElementById('pinSection').style.display = 'none';
            document.getElementById('uploadSection').style.display = 'block';
            showNotification('PIN verified and saved', 'success');
        } else {
            showNotification(result.error || 'Invalid PIN', 'error');
        }
    } catch (error) {
        showNotification('Network error', 'error');
    }
}

// Tab Switching
function switchTab(tabName, event) {
    // Hide all tabs
    document.querySelectorAll('.tab-content').forEach(tab => {
        tab.classList.remove('active');
    });
    document.querySelectorAll('.tab-btn').forEach(btn => {
        btn.classList.remove('active');
    });
    
    // Show selected tab
    document.getElementById(`${tabName}Tab`).classList.add('active');
    if (event && event.target) {
        event.target.classList.add('active');
    } else {
        // If called programmatically, find the button
        document.querySelectorAll('.tab-btn').forEach(btn => {
            if (btn.textContent.toLowerCase().includes(tabName)) {
                btn.classList.add('active');
            }
        });
    }
}

// File Upload Handling
const dropZone = document.getElementById('dropZone');
const fileInput = document.getElementById('fileInput');
const fileList = document.getElementById('fileList');
const uploadBtn = document.getElementById('uploadBtn');

// Click to browse
dropZone.addEventListener('click', (e) => {
    if (e.target.tagName !== 'BUTTON' && e.target.tagName !== 'LABEL') {
        fileInput.click();
    }
});

// Drag and drop
dropZone.addEventListener('dragover', (e) => {
    e.preventDefault();
    dropZone.classList.add('drag-over');
});

dropZone.addEventListener('dragleave', () => {
    dropZone.classList.remove('drag-over');
});

dropZone.addEventListener('drop', (e) => {
    e.preventDefault();
    dropZone.classList.remove('drag-over');
    
    const files = Array.from(e.dataTransfer.files);
    addFiles(files);
});

// File input change
fileInput.addEventListener('change', (e) => {
    const files = Array.from(e.target.files);
    addFiles(files);
});

function addFiles(files) {
    selectedFiles = [...selectedFiles, ...files];
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function removeFile(index) {
    selectedFiles.splice(index, 1);
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function renderFileList() {
    fileList.innerHTML = '';
    
    selectedFiles.forEach((file, index) => {
        const fileItem = document.createElement('div');
        fileItem.className = 'file-item';
        fileItem.innerHTML = `
            <div class="file-item-info">
                <i class="fas fa-file"></i>
                <span class="file-item-name">${file.name}</span>
            </div>
            <span class="file-item-size">${formatFileSize(file.size)}</span>
            <button type="button" class="btn-icon-sm btn-danger" onclick="removeFile(${index})">
                <i class="fas fa-times"></i>
            </button>
        `;
        fileList.appendChild(fileItem);
    });
}

// File Upload Form
document.getElementById('fileUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    if (selectedFiles.length === 0) {
        showNotification('Please select files', 'error');
        return;
    }
    
    uploadBtn.disabled = true;
    uploadBtn.innerHTML = '<span class="loading"></span> Uploading...';
    
    for (const file of selectedFiles) {
        const formData = new FormData();
        formData.append('file', file);
        formData.append('type', 'file');
        formData.append('pin', currentPin);
        
        const expires = document.getElementById('fileExpires').value;
        if (expires) {
            formData.append('expires_hours', expires);
        }
        
        try {
            const response = await fetch(`/${sessionCode}/upload`, {
                method: 'POST',
                body: formData
            });
            
            const result = await response.json();
            
            if (result.success) {
                showNotification(`${file.name} uploaded successfully`, 'success');
            } else {
                if (result.redirect) {
                    window.location.href = result.redirect;
                    return;
                }
                showNotification(`Failed to upload ${file.name}: ${result.error}`, 'error');
            }
        } catch (error) {
            showNotification(`Network error uploading ${file.name}`, 'error');
        }
    }
    
    selectedFiles = [];
    renderFileList();
    uploadBtn.innerHTML = '<i class="fas fa-upload"></i> Upload';
    uploadBtn.disabled = true;
    
    setTimeout(() => location.reload(), 2000);
});

// URL Upload Form
document.getElementById('urlUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    const formData = new FormData(e.target);
    formData.append('pin', currentPin);
    
    const submitBtn = e.target.querySelector('button[type="submit"]');
    submitBtn.disabled = true;
    submitBtn.innerHTML = '<span class="loading"></span> Saving...';
    
    try {
        const response = await fetch(`/${sessionCode}/upload`, {
            method: 'POST',
            body: formData
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('URL saved successfully', 'success');
            e.target.reset();
            setTimeout(() => location.reload(), 1000);
        } else {
            if (result.redirect) {
                window.location.href = result.redirect;
                return;
            }
            showNotification(result.error || 'Failed to save URL', 'error');
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save URL';
        }
    } catch (error) {
        showNotification('Network error', 'error');
        submitBtn.disabled = false;
        submitBtn.innerHTML = '<i class="fas fa-save"></i> Save URL';
    }
});

// Text Upload Form
document.getElementById('textUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    const formData = new FormData(e.target);
    formData.append('pin', currentPin);
    
    const submitBtn = e.target.querySelector('button[type="submit"]');
    submitBtn.disabled = true;
    submitBtn.innerHTML = '<span class="loading"></span> Saving...';
    
    try {
        const response = await fetch(`/${sessionCode}/upload`, {
            method: 'POST',
            body: formData
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('Text saved successfully', 'success');
            e.target.reset();
            setTimeout(() => location.reload(), 1000);
        } else {
            if (result.redirect) {
                window.location.href = result.redirect;
                return;
            }
            showNotification(result.error || 'Failed to save text', 'error');
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save Text';
        }
    } catch (error) {
        showNotification('Network error', 'error');
        submitBtn.disabled = false;
        submitBtn.innerHTML = '<i class="fas fa-save"></i> Save Text';
    }
});
