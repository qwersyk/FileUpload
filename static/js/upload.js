// Upload Page JavaScript

let selectedFiles = [];
const selectedFileKeys = new Set();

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
const folderInput = document.getElementById('folderInput');
const fileList = document.getElementById('fileList');
const uploadBtn = document.getElementById('uploadBtn');
const pickFilesBtn = document.getElementById('pickFilesBtn');
const pickFolderBtn = document.getElementById('pickFolderBtn');

// Click to browse
dropZone.addEventListener('click', (e) => {
    if (e.target.tagName !== 'BUTTON' && e.target.tagName !== 'LABEL') {
        fileInput.click();
    }
});

if (pickFilesBtn) {
    pickFilesBtn.addEventListener('click', () => fileInput.click());
}

if (pickFolderBtn) {
    pickFolderBtn.addEventListener('click', () => folderInput.click());
}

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
    fileInput.value = '';
});

folderInput.addEventListener('change', (e) => {
    const files = Array.from(e.target.files);
    addFiles(files);
    folderInput.value = '';
});

function addFiles(files) {
    const mappedFiles = files.map((file) => {
        const relativePath = file.webkitRelativePath || '';
        return { file, relativePath };
    });
    mappedFiles.forEach((entry) => {
        const key = `${entry.relativePath || ''}|${entry.file.name}|${entry.file.size}`;
        if (!selectedFileKeys.has(key)) {
            selectedFileKeys.add(key);
            selectedFiles.push(entry);
        }
    });
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function removeFile(index) {
    const removed = selectedFiles.splice(index, 1);
    if (removed.length) {
        const entry = removed[0];
        const key = `${entry.relativePath || ''}|${entry.file.name}|${entry.file.size}`;
        selectedFileKeys.delete(key);
    }
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function renderFileList() {
    fileList.innerHTML = '';
    
    selectedFiles.forEach((entry, index) => {
        const file = entry.file;
        const relativePath = entry.relativePath ? entry.relativePath.replace(file.name, '').replace(/\/$/, '') : '';
        const preview = getLocalPreview(file);
        const fileItem = document.createElement('div');
        fileItem.className = 'file-item';
        fileItem.innerHTML = `
            <div class="file-item-info">
                <div class="file-item-preview">${preview}</div>
                <div class="file-item-text">
                    <span class="file-item-name">${file.name}</span>
                    ${relativePath ? `<span class="file-item-path">${relativePath}</span>` : ''}
                </div>
            </div>
            <span class="file-item-size">${formatFileSize(file.size)}</span>
            <button type="button" class="btn-icon-sm btn-danger" onclick="removeFile(${index})">
                <i class="fas fa-times"></i>
            </button>
        `;
        fileList.appendChild(fileItem);
    });
}

function getLocalPreview(file) {
    const type = file.type || '';
    if (type.startsWith('image/')) {
        const url = URL.createObjectURL(file);
        return `<img src="${url}" alt="${file.name}" onload="URL.revokeObjectURL('${url}')">`;
    }
    if (type.startsWith('video/')) {
        return `<div class="file-preview-icon"><i class="fas fa-play"></i></div>`;
    }
    if (type === 'application/pdf') {
        return `<div class="file-preview-icon"><i class="fas fa-file-pdf"></i></div>`;
    }
    if (type.startsWith('text/')) {
        return `<div class="file-preview-icon"><i class="fas fa-file-alt"></i></div>`;
    }
    return `<div class="file-preview-icon"><i class="fas fa-file"></i></div>`;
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
    
    for (const entry of selectedFiles) {
        const file = entry.file;
        const formData = new FormData();
        formData.append('file', file);
        formData.append('type', 'file');
        formData.append('pin', currentPin);
        if (entry.relativePath) {
            formData.append('relative_path', entry.relativePath);
        }
        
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
    selectedFileKeys.clear();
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

// Uploads manager
const uploadsList = document.querySelector('.uploads-list');
if (uploadsList) {
    const selectAllCheckbox = document.getElementById('selectAllUploads');
    const downloadSelectedBtn = document.getElementById('downloadSelectedBtn');
    const downloadAllBtn = document.getElementById('downloadAllBtn');
    const uploadsSearch = document.getElementById('uploadsSearch');
    const uploadsFilter = document.getElementById('uploadsFilter');
    const uploadsSort = document.getElementById('uploadsSort');

    const uploadItems = Array.from(document.querySelectorAll('.upload-item'));

    const updateSelectionState = () => {
        const visibleItems = uploadItems.filter((item) => !item.classList.contains('is-hidden'));
        const selectedItems = visibleItems.filter((item) => item.querySelector('.upload-checkbox').checked);
        downloadSelectedBtn.disabled = selectedItems.length === 0;
        if (selectAllCheckbox) {
            selectAllCheckbox.checked = selectedItems.length > 0 && selectedItems.length === visibleItems.length;
            selectAllCheckbox.indeterminate = selectedItems.length > 0 && selectedItems.length < visibleItems.length;
        }
    };

    const applyFilters = () => {
        const searchValue = uploadsSearch.value.trim().toLowerCase();
        const typeFilter = uploadsFilter.value;

        uploadItems.forEach((item) => {
            const name = (item.dataset.uploadName || '').toLowerCase();
            const path = (item.dataset.uploadPath || '').toLowerCase();
            const type = item.dataset.uploadType || '';
            const matchesSearch = !searchValue || name.includes(searchValue) || path.includes(searchValue);
            const matchesType = typeFilter === 'all' || type === typeFilter;
            item.classList.toggle('is-hidden', !(matchesSearch && matchesType));
        });
        updateSelectionState();
    };

    const applySort = () => {
        const sortValue = uploadsSort.value;
        const items = [...uploadItems];
        const multiplier = sortValue === 'oldest' ? 1 : -1;
        items.sort((a, b) => {
            if (sortValue === 'name') {
                return (a.dataset.uploadName || '').localeCompare(b.dataset.uploadName || '');
            }
            if (sortValue === 'size') {
                return Number(a.dataset.uploadSize || 0) - Number(b.dataset.uploadSize || 0);
            }
            const dateA = new Date(a.dataset.uploadedAt || 0);
            const dateB = new Date(b.dataset.uploadedAt || 0);
            return (dateA - dateB) * multiplier;
        });
        items.forEach((item) => uploadsList.appendChild(item));
    };

    const getVisibleItems = () => uploadItems.filter((item) => !item.classList.contains('is-hidden'));

    const downloadBatch = async (items) => {
        const uploadIds = items.map((item) => Number(item.dataset.uploadId));
        if (!uploadIds.length) {
            showNotification('No uploads selected', 'error');
            return;
        }
        try {
            const response = await fetch(`/${sessionCode}/download-batch`, {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json'
                },
                body: JSON.stringify({ upload_ids: uploadIds })
            });
            if (!response.ok) {
                const result = await response.json();
                showNotification(result.error || 'Failed to download files', 'error');
                return;
            }
            const blob = await response.blob();
            const url = window.URL.createObjectURL(blob);
            const anchor = document.createElement('a');
            anchor.href = url;
            anchor.download = `${sessionCode}_uploads.zip`;
            document.body.appendChild(anchor);
            anchor.click();
            anchor.remove();
            window.URL.revokeObjectURL(url);
        } catch (error) {
            showNotification('Network error while downloading', 'error');
        }
    };

    uploadItems.forEach((item) => {
        const checkbox = item.querySelector('.upload-checkbox');
        checkbox.addEventListener('change', updateSelectionState);
    });

    if (selectAllCheckbox) {
        selectAllCheckbox.addEventListener('change', (event) => {
            const isChecked = event.target.checked;
            getVisibleItems().forEach((item) => {
                item.querySelector('.upload-checkbox').checked = isChecked;
            });
            updateSelectionState();
        });
    }

    if (downloadSelectedBtn) {
        downloadSelectedBtn.addEventListener('click', () => {
            const selected = getVisibleItems().filter((item) => item.querySelector('.upload-checkbox').checked);
            downloadBatch(selected);
        });
    }

    if (downloadAllBtn) {
        downloadAllBtn.addEventListener('click', () => {
            downloadBatch(getVisibleItems());
        });
    }

    uploadsSearch.addEventListener('input', applyFilters);
    uploadsFilter.addEventListener('change', applyFilters);
    uploadsSort.addEventListener('change', applySort);

    applyFilters();
    applySort();
}
